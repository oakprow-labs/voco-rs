#![cfg(feature = "fetch")]
#![allow(clippy::expect_used)]

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use voco_testdata::{Cache, CacheOutcome, HttpFetcher, LicenseAllowList, Manifest, Store};

const GATE: &str = "VOCO_REAL_DATA";

static SHARED_CACHE: Mutex<()> = Mutex::new(());

fn real_store() -> Option<(MutexGuard<'static, ()>, Store<HttpFetcher>)> {
    if std::env::var_os(GATE).is_none() {
        eprintln!("skipped: downloads the pinned real-data clips; set {GATE}=1 to run");
        return None;
    }
    let guard = SHARED_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = Cache::user_default().expect("a user cache directory");
    Some((
        guard,
        Store::new(
            Manifest::bundled().expect("bundled manifest parses"),
            cache,
            LicenseAllowList::default(),
            HttpFetcher::from_env().with_timeout(Duration::from_secs(600)),
        ),
    ))
}

#[test]
fn fetching_twice_is_a_cache_hit_with_every_checksum_matching() {
    let Some((_guard, store)) = real_store() else {
        return;
    };
    let first = store.ensure_all().expect("first run");
    assert!(!first.entries.is_empty());
    let second = store.ensure_all().expect("second run");
    assert_eq!(second.entries.len(), first.entries.len());
    for entry in &second.entries {
        assert_eq!(entry.outcome, CacheOutcome::Hit, "{}", entry.clip);
    }
}

#[test]
fn a_corrupted_real_clip_is_refetched() {
    let Some((_guard, store)) = real_store() else {
        return;
    };
    let report = store.ensure_all().expect("warm the cache");
    let smallest = report
        .entries
        .iter()
        .min_by_key(|e| {
            std::fs::metadata(&e.path)
                .map(|m| m.len())
                .unwrap_or(u64::MAX)
        })
        .expect("a clip");
    let mut bytes = std::fs::read(&smallest.path).expect("read");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&smallest.path, &bytes).expect("corrupt");
    let again = store.ensure(&smallest.clip).expect("refetch");
    assert_eq!(again.outcome, CacheOutcome::Refetched);
}

#[test]
fn every_clip_decodes_at_its_rate_with_segments_inside_it() {
    let Some((_guard, store)) = real_store() else {
        return;
    };
    let manifest = Manifest::bundled().expect("bundled");
    for clip in manifest.datasets().iter().flat_map(|d| &d.clips) {
        let loaded = store.load(&clip.id).expect("load");
        assert_eq!(loaded.audio.sample_rate, clip.sample_rate, "{}", clip.id);
        assert!(!loaded.audio.samples.is_empty(), "{}", clip.id);
        let length = Duration::from_secs_f64(
            loaded.audio.samples.len() as f64 / f64::from(clip.sample_rate),
        );
        for segment in &loaded.segments {
            assert!(
                segment.end <= length,
                "{}: {segment:?} past {length:?}",
                clip.id
            );
        }
    }
}
