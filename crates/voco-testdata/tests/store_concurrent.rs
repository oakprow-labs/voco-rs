#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use common::*;
use voco_testdata::{
    Cache, CacheOutcome, Clip, Dataset, Error, Fetcher, LicenseAllowList, Manifest, Store,
    sha256_hex,
};

struct SharedFetcher {
    files: HashMap<String, Vec<u8>>,
    calls: AtomicU32,
    delay: Duration,
    panic_once: AtomicBool,
    rendezvous: Option<Rendezvous>,
}

struct Rendezvous {
    arrived: Mutex<u32>,
    all_here: Condvar,
    parties: u32,
}

impl SharedFetcher {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        Self {
            files: files
                .iter()
                .map(|(path, bytes)| ((*path).to_string(), bytes.clone()))
                .collect(),
            calls: AtomicU32::new(0),
            delay: ms(100),
            panic_once: AtomicBool::new(false),
            rendezvous: None,
        }
    }

    fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }

    fn wait_for_others(&self, rendezvous: &Rendezvous) -> Result<(), Error> {
        let mut arrived = rendezvous.arrived.lock().expect("lock");
        *arrived += 1;
        rendezvous.all_here.notify_all();
        let (arrived, timeout) = rendezvous
            .all_here
            .wait_timeout_while(arrived, Duration::from_secs(10), |n| {
                *n < rendezvous.parties
            })
            .expect("wait");
        if timeout.timed_out() || *arrived < rendezvous.parties {
            return Err(Error::Fetch("the other fetch never started".into()));
        }
        Ok(())
    }
}

impl Fetcher for SharedFetcher {
    fn fetch(&self, _dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.panic_once.swap(false, Ordering::SeqCst) {
            panic!("fetcher failed on purpose");
        }
        if let Some(rendezvous) = &self.rendezvous {
            self.wait_for_others(rendezvous)?;
        }
        std::thread::sleep(self.delay);
        self.files
            .get(&clip.path)
            .cloned()
            .ok_or_else(|| Error::Fetch(format!("no such file {}", clip.path)))
    }
}

impl Fetcher for &SharedFetcher {
    fn fetch(&self, dataset: &Dataset, clip: &Clip) -> Result<Vec<u8>, Error> {
        (**self).fetch(dataset, clip)
    }
}

fn store_of<'a>(
    manifest: Manifest,
    dir: &TempDir,
    fetcher: &'a SharedFetcher,
) -> Store<&'a SharedFetcher> {
    Store::new(
        manifest,
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        fetcher,
    )
}

fn two_clip_manifest() -> Manifest {
    let sha = sha256_hex(&fixture_wav());
    let clips = format!(
        "{}{}",
        clip_toml("burst-a", "clips/a.wav", &sha),
        clip_toml("burst-b", "clips/b.wav", &sha)
    );
    Manifest::parse(&manifest_text(&dataset_toml(
        "synthetic",
        "CC0-1.0",
        &clips,
    )))
    .expect("manifest parses")
}

fn ensure_from_threads(
    store: &Store<&SharedFetcher>,
    clip: &str,
    threads: usize,
) -> Vec<voco_testdata::FetchEntry> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| scope.spawn(|| store.ensure(clip).expect("ensure")))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("thread"))
            .collect()
    })
}

fn count(entries: &[voco_testdata::FetchEntry], outcome: CacheOutcome) -> usize {
    entries
        .iter()
        .filter(|entry| entry.outcome == outcome)
        .count()
}

#[test]
fn concurrent_ensures_of_one_uncached_clip_fetch_it_once() {
    for threads in [2, 8] {
        let dir = TempDir::new();
        let fetcher = SharedFetcher::new(&[("clips/a.wav", fixture_wav())]);
        let store = store_of(good_manifest(), &dir, &fetcher);

        let entries = ensure_from_threads(&store, "burst-a", threads);

        assert_eq!(fetcher.calls(), 1, "{threads} threads");
        assert_eq!(count(&entries, CacheOutcome::Fetched), 1);
        assert_eq!(count(&entries, CacheOutcome::Hit), threads - 1);
        for entry in &entries {
            assert_eq!(entry.path, entries[0].path);
        }
        assert_eq!(
            std::fs::read(&entries[0].path).expect("file"),
            fixture_wav()
        );
    }
}

#[test]
fn concurrent_ensures_of_one_corrupt_clip_refetch_it_once() {
    let dir = TempDir::new();
    let fetcher = SharedFetcher::new(&[("clips/a.wav", fixture_wav())]);
    let store = store_of(good_manifest(), &dir, &fetcher);
    let path = store.ensure("burst-a").expect("first").path;
    std::fs::write(&path, b"corrupt").expect("corrupt");

    let entries = ensure_from_threads(&store, "burst-a", 8);

    assert_eq!(fetcher.calls(), 2);
    assert_eq!(count(&entries, CacheOutcome::Refetched), 1);
    assert_eq!(count(&entries, CacheOutcome::Hit), 7);
    assert_eq!(std::fs::read(&path).expect("file"), fixture_wav());
}

#[test]
fn different_clips_are_fetched_in_parallel() {
    let dir = TempDir::new();
    let mut fetcher = SharedFetcher::new(&[
        ("clips/a.wav", fixture_wav()),
        ("clips/b.wav", fixture_wav()),
    ]);
    fetcher.rendezvous = Some(Rendezvous {
        arrived: Mutex::new(0),
        all_here: Condvar::new(),
        parties: 2,
    });
    let store = store_of(two_clip_manifest(), &dir, &fetcher);

    std::thread::scope(|scope| {
        let a = scope.spawn(|| store.ensure("burst-a"));
        let b = scope.spawn(|| store.ensure("burst-b"));
        let a = a.join().expect("thread").expect("burst-a");
        let b = b.join().expect("thread").expect("burst-b");
        assert_eq!(a.outcome, CacheOutcome::Fetched);
        assert_eq!(b.outcome, CacheOutcome::Fetched);
    });
    assert_eq!(fetcher.calls(), 2);
}

#[test]
fn a_fetcher_that_panicked_does_not_wedge_later_ensures() {
    let dir = TempDir::new();
    let fetcher = SharedFetcher::new(&[("clips/a.wav", fixture_wav())]);
    fetcher.panic_once.store(true, Ordering::SeqCst);
    let store = store_of(good_manifest(), &dir, &fetcher);

    let panicked = std::thread::scope(|scope| scope.spawn(|| store.ensure("burst-a")).join());
    assert!(panicked.is_err());

    let entry = store.ensure("burst-a").expect("ensure after panic");
    assert_eq!(entry.outcome, CacheOutcome::Fetched);
    assert_eq!(std::fs::read(&entry.path).expect("file"), fixture_wav());
}
