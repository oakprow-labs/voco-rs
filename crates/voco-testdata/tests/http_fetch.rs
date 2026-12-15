#![cfg(feature = "fetch")]
#![allow(clippy::expect_used)]

mod common;
mod http_server;

use std::time::{Duration, Instant};

use common::*;
use http_server::{Reply, Server};
use voco_testdata::{
    Cache, CacheOutcome, Error, Fetcher, HttpFetcher, LicenseAllowList, Manifest, Store,
};

const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

fn fetch_clip(fetcher: &HttpFetcher, manifest: &Manifest) -> Result<Vec<u8>, Error> {
    let (dataset, clip) = manifest.clip("burst-a").expect("clip");
    fetcher.fetch(dataset, clip)
}

fn fetch_with(server_url: &str) -> Result<Vec<u8>, Error> {
    let fetcher = HttpFetcher::new().with_base_url(server_url);
    fetch_clip(&fetcher, &good_manifest())
}

fn fetcher_for(server: &Server) -> HttpFetcher {
    HttpFetcher::new().with_base_url(server.url())
}

fn manifest_for_path(path: &str) -> Manifest {
    Manifest::parse(&manifest_text(&dataset_toml(
        "synthetic",
        "CC0-1.0",
        &clip_toml("burst-a", path, &sha256_of(b"x")),
    )))
    .expect("manifest")
}

fn sha256_of(bytes: &[u8]) -> String {
    voco_testdata::sha256_hex(bytes)
}

#[test]
fn fetches_the_body_from_the_pinned_resolve_url() {
    let server = Server::serving(b"hello".to_vec());
    let body = fetch_with(&server.url()).expect("fetch");
    assert_eq!(body, b"hello");
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].path,
        format!("/datasets/example/synthetic/resolve/{REVISION}/clips/a.wav")
    );
    assert!(
        seen[0]
            .header("user-agent")
            .is_some_and(|ua| ua.starts_with("voco-testdata/"))
    );
}

#[test]
fn clip_paths_are_percent_encoded() {
    let server = Server::serving(b"x".to_vec());
    let manifest = manifest_for_path("clips/a b#c.wav");
    fetch_clip(&fetcher_for(&server), &manifest).expect("fetch");
    assert!(server.requests()[0].path.ends_with("/clips/a%20b%23c.wav"));
}

#[test]
fn error_statuses_are_fetch_errors_naming_the_status() {
    for code in [400u16, 401, 403, 404, 429, 500, 503] {
        let server = Server::start(move |_| Reply::Status(code));
        let err = fetch_with(&server.url()).expect_err("must fail");
        assert!(
            matches!(&err, Error::Fetch(m) if m.contains(&code.to_string())),
            "{code}: {err:?}"
        );
    }
}

#[test]
fn a_redirect_is_followed_including_a_relative_location() {
    let server = Server::start(|r| {
        if r.path.starts_with("/datasets/") {
            Reply::Redirect(302, "/cdn/blob".into())
        } else {
            Reply::Body(b"payload".to_vec())
        }
    });
    assert_eq!(fetch_with(&server.url()).expect("fetch"), b"payload");
    assert_eq!(server.count(), 2);
}

#[test]
fn every_redirect_status_is_followed() {
    for code in [301u16, 302, 303, 307, 308] {
        let server = Server::start(move |r| {
            if r.path.starts_with("/datasets/") {
                Reply::Redirect(code, "/cdn/blob".into())
            } else {
                Reply::Body(b"ok".to_vec())
            }
        });
        assert_eq!(fetch_with(&server.url()).expect("fetch"), b"ok", "{code}");
    }
}

#[test]
fn redirect_hops_are_capped_at_exactly_the_limit() {
    let hops = |n: usize| {
        Server::start(move |r| match r.path.strip_prefix("/hop/") {
            Some(i) => match i.parse::<usize>() {
                Ok(i) if i < n => Reply::Redirect(302, format!("/hop/{}", i + 1)),
                _ => Reply::Body(b"end".to_vec()),
            },
            None => Reply::Redirect(302, "/hop/1".into()),
        })
    };
    let at_limit = hops(5);
    let fetcher = HttpFetcher::new()
        .with_base_url(at_limit.url())
        .with_max_redirects(5);
    assert_eq!(
        fetch_clip(&fetcher, &good_manifest()).expect("5 redirects are allowed"),
        b"end"
    );
    let over = hops(6);
    let fetcher = HttpFetcher::new()
        .with_base_url(over.url())
        .with_max_redirects(5);
    let err = fetch_clip(&fetcher, &good_manifest()).expect_err("6 redirects are refused");
    assert!(
        matches!(&err, Error::Fetch(m) if m.contains("redirect")),
        "{err:?}"
    );
}

#[test]
fn a_redirect_without_location_is_an_error() {
    let server = Server::start(|_| Reply::Status(302));
    assert!(matches!(fetch_with(&server.url()), Err(Error::Fetch(_))));
}

#[test]
fn body_cap_accepts_at_and_under_and_refuses_over() {
    for (len, ok) in [(99usize, true), (100, true), (101, false)] {
        let server = Server::serving(vec![7u8; len]);
        let fetcher = fetcher_for(&server).with_max_bytes(100);
        let got = fetch_clip(&fetcher, &good_manifest());
        assert_eq!(got.is_ok(), ok, "length {len}: {got:?}");
        if let Err(err) = got {
            assert!(
                matches!(&err, Error::Fetch(m) if m.contains("limit")),
                "{err:?}"
            );
        }
    }
}

#[test]
fn body_cap_also_applies_without_a_content_length() {
    for (len, ok) in [(2000usize, true), (2500, true), (2501, false)] {
        let server = Server::start(move |_| Reply::Chunked(vec![1u8; len]));
        let fetcher = fetcher_for(&server).with_max_bytes(2500);
        assert_eq!(fetch_clip(&fetcher, &good_manifest()).is_ok(), ok, "{len}");
    }
}

#[test]
fn a_truncated_body_is_an_error() {
    let server = Server::start(|_| {
        Reply::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabcd".to_vec(),
        )
    });
    assert!(matches!(fetch_with(&server.url()), Err(Error::Fetch(_))));
}

#[test]
fn a_silent_server_times_out() {
    let server = Server::start(|_| Reply::Hang);
    let fetcher = fetcher_for(&server).with_timeout(Duration::from_millis(300));
    let started = Instant::now();
    let err = fetch_clip(&fetcher, &good_manifest()).expect_err("must time out");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        matches!(&err, Error::Fetch(m) if m.contains("timed out")),
        "{err:?}"
    );
}

#[test]
fn a_refused_connection_is_a_fetch_error() {
    let fetcher = HttpFetcher::new().with_base_url("http://127.0.0.1:1");
    assert!(matches!(
        fetch_clip(&fetcher, &good_manifest()),
        Err(Error::Fetch(_))
    ));
}

#[test]
fn the_token_is_sent_to_the_base_host_as_a_bearer() {
    let server = Server::serving(b"x".to_vec());
    let fetcher = fetcher_for(&server).with_token("secret-token");
    fetch_clip(&fetcher, &good_manifest()).expect("fetch");
    assert_eq!(
        server.requests()[0].header("authorization"),
        Some("Bearer secret-token")
    );
}

#[test]
fn no_token_means_no_authorization_header() {
    let server = Server::serving(b"x".to_vec());
    fetch_clip(&fetcher_for(&server), &good_manifest()).expect("fetch");
    assert_eq!(server.requests()[0].header("authorization"), None);
}

#[test]
fn the_token_is_not_forwarded_to_another_host() {
    let target = Server::serving(b"cdn-bytes".to_vec());
    let target_port = target.port();
    let origin =
        Server::start(move |_| Reply::Redirect(302, format!("http://localhost:{target_port}/cdn")));
    let fetcher = fetcher_for(&origin).with_token("secret-token");
    assert_eq!(
        fetch_clip(&fetcher, &good_manifest()).expect("fetch"),
        b"cdn-bytes"
    );
    assert_eq!(
        origin.requests()[0].header("authorization"),
        Some("Bearer secret-token")
    );
    assert_eq!(target.requests()[0].header("authorization"), None);
}

#[test]
fn the_token_is_kept_on_a_same_host_redirect() {
    let server = Server::start(|r| {
        if r.path.starts_with("/datasets/") {
            Reply::Redirect(302, "/cdn".into())
        } else {
            Reply::Body(b"x".to_vec())
        }
    });
    let fetcher = fetcher_for(&server).with_token("secret-token");
    fetch_clip(&fetcher, &good_manifest()).expect("fetch");
    assert_eq!(
        server.requests()[1].header("authorization"),
        Some("Bearer secret-token")
    );
}

#[test]
fn plain_http_is_refused_except_for_loopback() {
    for base in [
        "http://example.com",
        "http://192.0.2.1",
        "http://localhost.example.com",
        "ftp://127.0.0.1",
    ] {
        let fetcher = HttpFetcher::new().with_base_url(base);
        let started = Instant::now();
        let err = fetch_clip(&fetcher, &good_manifest()).expect_err(base);
        assert!(matches!(&err, Error::Fetch(_)), "{base}: {err:?}");
        assert!(started.elapsed() < Duration::from_secs(2), "{base}");
    }
    let server = Server::serving(b"x".to_vec());
    for base in [server.url(), server.localhost_url()] {
        let fetcher = HttpFetcher::new().with_base_url(base);
        assert!(fetch_clip(&fetcher, &good_manifest()).is_ok());
    }
}

#[test]
fn a_redirect_to_plain_http_on_another_host_is_refused() {
    let server = Server::start(|_| Reply::Redirect(302, "http://192.0.2.1/x".into()));
    let err = fetch_with(&server.url()).expect_err("must refuse");
    assert!(matches!(err, Error::Fetch(_)));
    assert_eq!(server.count(), 1);
}

fn store_over(dir: &TempDir, fetcher: HttpFetcher) -> Store<HttpFetcher> {
    Store::new(
        good_manifest(),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        fetcher,
    )
}

#[test]
fn second_run_is_a_cache_hit_with_no_request() {
    let server = Server::serving(fixture_wav());
    let dir = TempDir::new();
    let store = store_over(&dir, fetcher_for(&server));
    assert_eq!(
        store.ensure("burst-a").expect("first").outcome,
        CacheOutcome::Fetched
    );
    assert_eq!(server.count(), 1);
    assert_eq!(
        store.ensure("burst-a").expect("second").outcome,
        CacheOutcome::Hit
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn a_corrupted_cache_file_is_refetched() {
    let server = Server::serving(fixture_wav());
    let dir = TempDir::new();
    let store = store_over(&dir, fetcher_for(&server));
    let first = store.ensure("burst-a").expect("first");
    std::fs::write(&first.path, b"corrupt").expect("corrupt");
    let again = store.ensure("burst-a").expect("second");
    assert_eq!(again.outcome, CacheOutcome::Refetched);
    assert_eq!(server.count(), 2);
    assert_eq!(std::fs::read(&again.path).expect("read"), fixture_wav());
}

#[test]
fn wrong_bytes_from_the_server_are_rejected_and_not_cached() {
    let server = Server::serving(b"not the clip".to_vec());
    let dir = TempDir::new();
    let store = store_over(&dir, fetcher_for(&server));
    assert!(matches!(
        store.ensure("burst-a"),
        Err(Error::ChecksumMismatch { .. })
    ));
    let manifest = good_manifest();
    let (dataset, clip) = manifest.clip("burst-a").expect("clip");
    assert!(!Cache::new(dir.path()).clip_path(dataset, clip).exists());
}

#[test]
fn real_hub_download_over_https_follows_the_cdn_redirect() {
    if std::env::var_os("VOCO_REAL_DATA").is_none() {
        eprintln!("skipped: needs the network; set VOCO_REAL_DATA=1 to run");
        return;
    }
    let manifest = Manifest::parse(&manifest_text(
        &dataset_toml(
            "musan-noise",
            "CC0-1.0",
            &clip_toml(
                "n0",
                "noise/free-sound/noise-free-sound-0006.wav",
                &sha256_of(b"x"),
            ),
        )
        .replace("example/musan-noise", "bilguun/musan-noise")
        .replace(REVISION, "d179de7b0c6adf58bf295495b481386b8fdb97c1"),
    ))
    .expect("manifest");
    let bytes = fetch_clip_id(&HttpFetcher::from_env(), &manifest, "n0").expect("download");
    assert_eq!(bytes.len(), 248_690);
    assert_eq!(&bytes[..4], b"RIFF");
}

fn fetch_clip_id(fetcher: &HttpFetcher, manifest: &Manifest, id: &str) -> Result<Vec<u8>, Error> {
    let (dataset, clip) = manifest.clip(id).expect("clip");
    fetcher.fetch(dataset, clip)
}
