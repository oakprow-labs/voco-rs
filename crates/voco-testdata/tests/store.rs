#![allow(clippy::expect_used)]

mod common;

use common::*;
use voco_testdata::{
    Cache, CacheOutcome, Error, LicenseAllowList, Manifest, NoFetcher, SegmentLabel, Store,
    sha256_hex,
};

fn cached_path(dir: &TempDir) -> std::path::PathBuf {
    let m = good_manifest();
    let (d, c) = m.clip("burst-a").expect("clip");
    Cache::new(dir.path()).clip_path(d, c)
}

#[test]
fn cache_path_is_under_root_and_keyed_by_dataset_and_revision() {
    let dir = TempDir::new();
    let path = cached_path(&dir);
    assert!(path.starts_with(dir.path()));
    let text = path.to_string_lossy();
    assert!(text.contains("synthetic"));
    assert!(text.contains("0123456789abcdef0123456789abcdef01234567"));
    assert!(text.ends_with("clips/a.wav"));
}

#[test]
fn a_new_revision_does_not_reuse_the_old_cache_entry() {
    let m = good_manifest();
    let (d, c) = m.clip("burst-a").expect("clip");
    let mut d2 = d.clone();
    d2.revision = "fedcba9876543210fedcba9876543210fedcba98".into();
    let cache = Cache::new("/cache");
    assert_ne!(cache.clip_path(d, c), cache.clip_path(&d2, c));
}

#[test]
fn user_default_cache_is_outside_the_repository() {
    if let Some(cache) = Cache::user_default() {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(!cache.root().starts_with(repo.join("../..")));
    }
}

#[test]
fn first_ensure_fetches_and_second_is_a_cache_hit() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    let store = store(&dir, &fetcher);

    let first = store.ensure("burst-a").expect("first");
    assert_eq!(first.outcome, CacheOutcome::Fetched);
    assert_eq!(first.path, cached_path(&dir));
    assert_eq!(std::fs::read(&first.path).expect("file"), fixture_wav());

    let second = store.ensure("burst-a").expect("second");
    assert_eq!(second.outcome, CacheOutcome::Hit);
    assert_eq!(fetcher.calls.get(), 1);
}

#[test]
fn the_fetcher_is_asked_for_the_pinned_repo_revision_and_path() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    store(&dir, &fetcher).ensure("burst-a").expect("ensure");
    assert_eq!(
        fetcher.log.borrow().as_slice(),
        ["example/synthetic@0123456789abcdef0123456789abcdef01234567:clips/a.wav"]
    );
}

#[test]
fn a_corrupted_cache_file_is_detected_and_refetched() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    let store = store(&dir, &fetcher);
    let path = store.ensure("burst-a").expect("first").path;

    let mut bad = std::fs::read(&path).expect("read");
    bad[100] ^= 0xff;
    std::fs::write(&path, &bad).expect("corrupt");

    let again = store.ensure("burst-a").expect("again");
    assert_eq!(again.outcome, CacheOutcome::Refetched);
    assert_eq!(fetcher.calls.get(), 2);
    assert_eq!(
        sha256_hex(&std::fs::read(&path).expect("read")),
        sha256_hex(&fixture_wav())
    );
}

#[test]
fn a_truncated_or_empty_cache_file_is_also_refetched() {
    for keep in [0usize, 10] {
        let dir = TempDir::new();
        let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
        let store = store(&dir, &fetcher);
        let path = store.ensure("burst-a").expect("first").path;
        let bytes = std::fs::read(&path).expect("read");
        std::fs::write(&path, &bytes[..keep]).expect("truncate");
        assert_eq!(
            store.ensure("burst-a").expect("again").outcome,
            CacheOutcome::Refetched
        );
    }
}

#[test]
fn fetched_bytes_with_the_wrong_checksum_are_an_error_and_are_not_cached() {
    let dir = TempDir::new();
    let mut wrong = fixture_wav();
    wrong[200] ^= 1;
    let fetcher = FakeFetcher::new(&[("clips/a.wav", wrong.clone())]);
    let store = store(&dir, &fetcher);

    match store.ensure("burst-a") {
        Err(Error::ChecksumMismatch {
            clip,
            expected,
            actual,
        }) => {
            assert_eq!(clip, "burst-a");
            assert_eq!(expected, sha256_hex(&fixture_wav()));
            assert_eq!(actual, sha256_hex(&wrong));
        }
        other => panic!("expected ChecksumMismatch, got {other:?}"),
    }
    assert!(!cached_path(&dir).exists());
}

#[test]
fn a_failing_fetcher_surfaces_its_error() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[]);
    assert!(matches!(
        store(&dir, &fetcher).ensure("burst-a"),
        Err(Error::Fetch(_))
    ));
}

#[test]
fn unknown_clip_is_an_error_before_any_fetch() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    assert_eq!(
        store(&dir, &fetcher).ensure("nope"),
        Err(Error::UnknownClip("nope".into()))
    );
    assert_eq!(fetcher.calls.get(), 0);
}

#[test]
fn a_clip_whose_licence_is_not_allowed_is_refused_before_any_fetch_or_read() {
    let dir = TempDir::new();
    let text = manifest_text(&dataset_toml(
        "esc50",
        "CC-BY-NC-3.0",
        &clip_toml("noisy", "n.wav", &sha256_hex(&fixture_wav())),
    ));
    let fetcher = FakeFetcher::new(&[("n.wav", fixture_wav())]);
    let store = Store::new(
        Manifest::parse(&text).expect("parses"),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        &fetcher,
    );
    let expected = Err(Error::LicenseNotAllowed {
        dataset: "esc50".into(),
        license: "CC-BY-NC-3.0".into(),
    });
    assert_eq!(store.ensure("noisy"), expected);
    assert_eq!(
        store.load("noisy").map(|_| ()),
        expected.map(|_: voco_testdata::FetchEntry| ())
    );
    assert_eq!(fetcher.calls.get(), 0);
}

#[test]
fn a_licence_not_allowed_is_refused_even_when_the_file_is_already_cached() {
    let dir = TempDir::new();
    let text = manifest_text(&dataset_toml(
        "demand",
        "CC-BY-SA-3.0",
        &clip_toml("noisy", "n.wav", &sha256_hex(&fixture_wav())),
    ));
    let manifest = Manifest::parse(&text).expect("parses");
    let (d, c) = manifest.clip("noisy").expect("clip");
    let path = Cache::new(dir.path()).clip_path(d, c);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, fixture_wav()).expect("write");

    let store = Store::new(
        manifest,
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        NoFetcher,
    );
    assert!(matches!(
        store.load("noisy"),
        Err(Error::LicenseNotAllowed { .. })
    ));
}

#[test]
fn load_returns_audio_segments_and_provenance() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    let loaded = store(&dir, &fetcher).load("burst-a").expect("load");
    assert_eq!(loaded.clip, "burst-a");
    assert_eq!(loaded.dataset, "synthetic");
    assert_eq!(loaded.license, "CC0-1.0");
    assert_eq!(loaded.attribution, "Generated for tests");
    assert_eq!(loaded.audio.sample_rate, 16_000);
    assert_eq!(loaded.audio.samples.len(), 48_000);
    assert_eq!(loaded.segments.len(), 2);
    assert_eq!(loaded.segments[0].label, SegmentLabel::Speech);
}

#[test]
fn load_verifies_the_checksum_of_an_already_cached_file() {
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.wav", fixture_wav())]);
    let store = store(&dir, &fetcher);
    let path = store.ensure("burst-a").expect("ensure").path;
    let mut bad = fixture_wav();
    bad[300] ^= 0x10;
    std::fs::write(&path, bad).expect("corrupt");

    let loaded = store.load("burst-a").expect("load repairs the cache");
    assert_eq!(loaded.audio.samples.len(), 48_000);
    assert_eq!(fetcher.calls.get(), 2);
}

#[test]
fn offline_store_loads_cached_clips_and_never_fetches() {
    let dir = TempDir::new();
    let path = cached_path(&dir);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, fixture_wav()).expect("write");

    let store = Store::new(
        good_manifest(),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        NoFetcher,
    );
    assert!(store.load("burst-a").is_ok());
}

#[test]
fn offline_store_with_nothing_cached_is_an_error() {
    let dir = TempDir::new();
    let store = Store::new(
        good_manifest(),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        NoFetcher,
    );
    assert!(matches!(store.ensure("burst-a"), Err(Error::Fetch(_))));
}

#[test]
fn ensure_all_twice_is_all_fetched_then_all_hits_and_reports_every_clip() {
    let dir = TempDir::new();
    let a = clip_toml("a", "a.wav", &sha256_hex(&fixture_wav()));
    let b = clip_toml("b", "sub/b.wav", &sha256_hex(&fixture_wav()));
    let text = manifest_text(&dataset_toml("synthetic", "CC0-1.0", &format!("{a}{b}")));
    let fetcher = FakeFetcher::new(&[("a.wav", fixture_wav()), ("sub/b.wav", fixture_wav())]);
    let store = Store::new(
        Manifest::parse(&text).expect("parses"),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        &fetcher,
    );

    let first = store.ensure_all().expect("first");
    let outcomes: Vec<_> = first
        .entries
        .iter()
        .map(|e| (e.clip.as_str(), e.outcome))
        .collect();
    assert_eq!(
        outcomes,
        [("a", CacheOutcome::Fetched), ("b", CacheOutcome::Fetched)]
    );

    let second = store.ensure_all().expect("second");
    assert!(
        second
            .entries
            .iter()
            .all(|e| e.outcome == CacheOutcome::Hit)
    );
    assert_eq!(fetcher.calls.get(), 2);

    let text = second.to_string();
    assert!(text.contains("a") && text.contains("b"));
    assert!(text.to_lowercase().contains("hit"));
    assert!(first.to_string().to_lowercase().contains("fetched"));
}

#[test]
fn ensure_all_refuses_the_whole_manifest_if_any_licence_is_not_allowed() {
    let dir = TempDir::new();
    let good = dataset_toml(
        "ok",
        "CC0-1.0",
        &clip_toml("c1", "a.wav", &sha256_hex(&fixture_wav())),
    );
    let bad = dataset_toml(
        "demand",
        "CC-BY-SA-3.0",
        &clip_toml("c2", "b.wav", &sha256_hex(&fixture_wav())),
    );
    let fetcher = FakeFetcher::new(&[("a.wav", fixture_wav()), ("b.wav", fixture_wav())]);
    let store = Store::new(
        Manifest::parse(&manifest_text(&format!("{good}{bad}"))).expect("parses"),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        &fetcher,
    );
    assert!(matches!(
        store.ensure_all(),
        Err(Error::LicenseNotAllowed { .. })
    ));
    assert_eq!(fetcher.calls.get(), 0);
}

#[test]
fn a_url_only_dataset_caches_under_its_id_without_a_revision() {
    let text = manifest_text(&url_dataset_toml(
        "direct",
        &url_clip_toml(
            "u",
            "m/a.wav",
            &sha256_hex(&fixture_wav()),
            "https://example.org/a.wav",
        ),
    ));
    let m = Manifest::parse(&text).expect("parses");
    let (d, c) = m.clip("u").expect("clip");
    let cache = Cache::new("/cache");
    assert_eq!(
        cache.clip_path(d, c),
        std::path::Path::new("/cache/direct/m/a.wav")
    );
}
