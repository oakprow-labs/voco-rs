#![cfg(feature = "fetch")]
#![allow(clippy::expect_used)]

mod common;
mod http_server;

use std::sync::Barrier;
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

fn ensure_twice_at_once(corrupt_first: bool) {
    let server = Server::serving(fixture_wav());
    for run in 0..50 {
        let dir = TempDir::new();
        let store = store_over(&dir, fetcher_for(&server));
        let path = {
            let m = good_manifest();
            let (d, c) = m.clip("burst-a").expect("clip");
            Cache::new(dir.path()).clip_path(d, c)
        };
        if corrupt_first {
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(&path, b"corrupt").expect("corrupt");
        }
        let barrier = Barrier::new(2);
        let results: Vec<_> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..2)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        store.ensure("burst-a")
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|t| t.join().expect("thread"))
                .collect()
        });
        for result in &results {
            assert!(result.is_ok(), "run {run}: {results:?}");
        }
        assert_eq!(std::fs::read(&path).expect("read"), fixture_wav());
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().expect("parent"))
            .expect("list")
            .map(|e| e.expect("entry").file_name())
            .filter(|name| name.to_string_lossy().ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "run {run}: {leftovers:?}");
    }
}

#[test]
fn two_threads_filling_one_clip_at_once_both_succeed() {
    ensure_twice_at_once(false);
}

#[test]
fn two_threads_repairing_one_corrupt_clip_at_once_both_succeed() {
    ensure_twice_at_once(true);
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

fn direct_manifest(url: &str) -> Manifest {
    Manifest::parse(&manifest_text(&url_dataset_toml(
        "direct",
        &url_clip_toml("u", "m/a.wav", &sha256_of(b"x"), url),
    )))
    .expect("manifest")
}

fn counting(replies: Vec<Reply>, last: fn() -> Reply) -> Server {
    let replies = std::sync::Mutex::new(replies.into_iter());
    Server::start(move |_| replies.lock().expect("lock").next().unwrap_or_else(last))
}

fn ok_body() -> Reply {
    Reply::Body(b"done".to_vec())
}

fn always_503() -> Reply {
    Reply::Status(503)
}

fn quick_retries(server: &Server, retries: u32) -> HttpFetcher {
    fetcher_for(server)
        .with_retries(retries)
        .with_retry_delay(Duration::from_millis(10))
}

#[test]
fn a_clip_url_is_fetched_as_given_not_from_the_hub() {
    let server = Server::serving(b"direct".to_vec());
    let manifest = direct_manifest(&format!("{}/files/a.wav", server.url()));
    let hub = HttpFetcher::new().with_base_url("http://127.0.0.1:1");
    assert_eq!(
        fetch_clip_id(&hub, &manifest, "u").expect("fetch"),
        b"direct"
    );
    assert_eq!(server.requests()[0].path, "/files/a.wav");
}

#[test]
fn the_token_is_not_sent_to_a_clip_url_on_another_host() {
    let hub = Server::serving(b"hub".to_vec());
    let direct = Server::serving(b"direct".to_vec());
    let manifest = direct_manifest(&format!("{}/a.wav", direct.url()));
    let fetcher = fetcher_for(&hub).with_token("secret-token");
    fetch_clip_id(&fetcher, &manifest, "u").expect("fetch");
    assert_eq!(direct.requests()[0].header("authorization"), None);
    assert_eq!(hub.count(), 0);
}

#[test]
fn a_plain_http_clip_url_is_refused_off_loopback() {
    let manifest = direct_manifest("http://192.0.2.1/a.wav");
    let err = fetch_clip_id(&HttpFetcher::new(), &manifest, "u").expect_err("refused");
    assert!(
        matches!(&err, Error::Fetch(m) if m.contains("http")),
        "{err:?}"
    );
}

#[test]
fn without_retries_a_503_is_tried_once() {
    let server = counting(vec![], always_503);
    let err = fetch_clip(&fetcher_for(&server), &good_manifest()).expect_err("fails");
    assert!(
        matches!(&err, Error::Fetch(m) if m.contains("503")),
        "{err:?}"
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn transient_statuses_are_retried_until_success() {
    for code in [429u16, 500, 502, 503, 504] {
        let server = Server::start({
            let n = std::sync::atomic::AtomicUsize::new(0);
            move |_| {
                if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                    Reply::Status(code)
                } else {
                    ok_body()
                }
            }
        });
        let body = fetch_clip(&quick_retries(&server, 2), &good_manifest()).expect("retried");
        assert_eq!(body, b"done", "{code}");
        assert_eq!(server.count(), 3, "{code}");
    }
}

#[test]
fn retries_stop_at_exactly_the_limit() {
    let server = counting(vec![], always_503);
    let err = fetch_clip(&quick_retries(&server, 2), &good_manifest()).expect_err("gives up");
    assert!(
        matches!(&err, Error::Fetch(m) if m.contains("503")),
        "{err:?}"
    );
    assert_eq!(server.count(), 3);
}

#[test]
fn permanent_statuses_are_not_retried() {
    for code in [400u16, 401, 403, 404] {
        let server = Server::start(move |_| Reply::Status(code));
        let err = fetch_clip(&quick_retries(&server, 3), &good_manifest()).expect_err("fails");
        assert!(matches!(&err, Error::Fetch(m) if m.contains(&code.to_string())));
        assert_eq!(server.count(), 1, "{code}");
    }
}

#[test]
fn a_dropped_connection_is_retried() {
    let server = counting(
        vec![
            Reply::Raw(Vec::new()),
            Reply::Raw(
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nab".to_vec(),
            ),
        ],
        ok_body,
    );
    let body = fetch_clip(&quick_retries(&server, 2), &good_manifest()).expect("retried");
    assert_eq!(body, b"done");
    assert_eq!(server.count(), 3);
}

#[test]
fn a_timed_out_attempt_is_retried() {
    let server = counting(vec![Reply::Hang], ok_body);
    let fetcher = quick_retries(&server, 1).with_timeout(Duration::from_millis(300));
    assert_eq!(
        fetch_clip(&fetcher, &good_manifest()).expect("retried"),
        b"done"
    );
    assert_eq!(server.count(), 2);
}

#[test]
fn the_body_cap_is_not_retried() {
    let server = Server::serving(vec![0u8; 101]);
    let fetcher = quick_retries(&server, 3).with_max_bytes(100);
    assert!(fetch_clip(&fetcher, &good_manifest()).is_err());
    assert_eq!(server.count(), 1);
}

#[test]
fn the_delay_doubles_between_attempts() {
    let server = counting(vec![], always_503);
    let fetcher = fetcher_for(&server)
        .with_retries(3)
        .with_retry_delay(Duration::from_millis(40));
    let started = Instant::now();
    fetch_clip(&fetcher, &good_manifest()).expect_err("gives up");
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(40 + 80 + 160), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn from_env_retries_transient_failures() {
    let server = counting(vec![Reply::Status(503)], ok_body);
    let fetcher = HttpFetcher::from_env()
        .with_base_url(server.url())
        .with_retry_delay(Duration::from_millis(10));
    assert_eq!(
        fetch_clip(&fetcher, &good_manifest()).expect("retried"),
        b"done"
    );
    assert_eq!(server.count(), 2);
}

fn status_with_retry_after(code: u16, value: &str) -> Reply {
    Reply::Raw(
        format!(
            "HTTP/1.1 {code} X\r\nRetry-After: {value}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes(),
    )
}

fn once_then_ok(first: Reply) -> Server {
    counting(vec![first], ok_body)
}

fn timed_fetch(fetcher: HttpFetcher, limit: Duration) -> Duration {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        let got = fetch_clip(&fetcher, &good_manifest());
        let _ = tx.send((got, started.elapsed()));
    });
    let (got, took) = rx
        .recv_timeout(limit)
        .expect("fetch did not finish within its time limit");
    assert_eq!(got.expect("retried"), b"done");
    took
}

fn retry_after_fetcher(server: &Server, delay: Duration, cap: Duration) -> HttpFetcher {
    fetcher_for(server)
        .with_retries(1)
        .with_retry_delay(delay)
        .with_max_retry_after(cap)
}

#[test]
fn retry_after_seconds_replace_the_doubling_delay() {
    for code in [429u16, 503] {
        let server = once_then_ok(status_with_retry_after(code, "1"));
        let fetcher =
            retry_after_fetcher(&server, Duration::from_millis(10), Duration::from_secs(5));
        let took = timed_fetch(fetcher, Duration::from_secs(5));
        assert!(took >= Duration::from_secs(1), "{code}: {took:?}");
        assert!(took < Duration::from_secs(4), "{code}: {took:?}");
        assert_eq!(server.count(), 2, "{code}");
    }
}

#[test]
fn retry_after_exactly_at_the_cap_waits_the_full_value() {
    let server = once_then_ok(status_with_retry_after(503, "1"));
    let fetcher = retry_after_fetcher(&server, Duration::from_millis(10), Duration::from_secs(1));
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn retry_after_over_the_cap_waits_only_the_cap() {
    let server = once_then_ok(status_with_retry_after(503, "2"));
    let fetcher = retry_after_fetcher(
        &server,
        Duration::from_millis(10),
        Duration::from_millis(1999),
    );
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took >= Duration::from_millis(1999), "{took:?}");
    assert!(took < Duration::from_secs(4), "{took:?}");

    let server = once_then_ok(status_with_retry_after(503, "60"));
    let fetcher = retry_after_fetcher(
        &server,
        Duration::from_millis(10),
        Duration::from_millis(300),
    );
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn a_zero_retry_after_retries_at_once() {
    let server = once_then_ok(status_with_retry_after(503, "0"));
    let fetcher = retry_after_fetcher(&server, Duration::from_secs(3), Duration::from_secs(5));
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(server.count(), 2);
}

#[test]
fn without_retry_after_the_doubling_delay_is_unchanged() {
    let server = counting(vec![Reply::Status(503), Reply::Status(503)], ok_body);
    let fetcher = fetcher_for(&server)
        .with_retries(2)
        .with_retry_delay(Duration::from_millis(200))
        .with_max_retry_after(Duration::from_millis(10));
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took >= Duration::from_millis(200 + 400), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(server.count(), 3);
}

#[test]
fn an_unusable_retry_after_falls_back_to_the_doubling_delay() {
    for value in [
        "soon",
        "-3",
        "3.5",
        "+3",
        "0x10",
        "Wednesday, 21-Oct-15 07:28:00 GMT",
        "Wed Oct 21 07:28:00 2015",
        "Wed, 21 Oct 2015 07:28:00",
    ] {
        let server = once_then_ok(status_with_retry_after(503, value));
        let fetcher =
            retry_after_fetcher(&server, Duration::from_millis(300), Duration::from_secs(5));
        let took = timed_fetch(fetcher, Duration::from_secs(5));
        assert!(took >= Duration::from_millis(300), "{value}: {took:?}");
        assert!(took < Duration::from_secs(2), "{value}: {took:?}");
        assert_eq!(server.count(), 2, "{value}");
    }
}

#[test]
fn a_retry_after_date_in_the_past_retries_at_once() {
    let server = once_then_ok(status_with_retry_after(
        503,
        "Sun, 06 Nov 1994 08:49:37 GMT",
    ));
    let fetcher = retry_after_fetcher(&server, Duration::from_secs(3), Duration::from_secs(5));
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(server.count(), 2);
}

#[test]
fn retry_after_on_other_transient_statuses_is_ignored() {
    for code in [500u16, 502, 504] {
        let server = once_then_ok(status_with_retry_after(code, "0"));
        let fetcher =
            retry_after_fetcher(&server, Duration::from_millis(300), Duration::from_secs(5));
        let took = timed_fetch(fetcher, Duration::from_secs(5));
        assert!(took >= Duration::from_millis(300), "{code}: {took:?}");
        assert_eq!(server.count(), 2, "{code}");
    }
}

#[test]
fn a_huge_retry_after_is_held_to_the_cap() {
    let server = once_then_ok(status_with_retry_after(503, "99999999999999999999999999"));
    let fetcher = retry_after_fetcher(
        &server,
        Duration::from_millis(10),
        Duration::from_millis(300),
    );
    let took = timed_fetch(fetcher, Duration::from_secs(5));
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

const MS: Duration = Duration::from_millis(1);

fn paced(gap: Duration, pieces: usize) -> Reply {
    Reply::Paced {
        length: pieces,
        pieces: vec![(gap, b"x".to_vec()); pieces],
    }
}

fn stalled() -> Reply {
    Reply::Paced {
        length: 10,
        pieces: vec![(Duration::ZERO, b"ab".to_vec())],
    }
}

fn fetch_within(fetcher: HttpFetcher, limit: Duration) -> (Result<Vec<u8>, Error>, Duration) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        let got = fetch_clip(&fetcher, &good_manifest());
        let _ = tx.send((got, started.elapsed()));
    });
    rx.recv_timeout(limit)
        .expect("fetch did not finish within its time limit")
}

fn idle_fetcher(server: &Server, idle: Duration) -> HttpFetcher {
    fetcher_for(server)
        .with_timeout(Duration::from_secs(10))
        .with_idle_timeout(idle)
}

fn assert_stalled(got: &Result<Vec<u8>, Error>) {
    assert!(
        matches!(got, Err(Error::Fetch(m)) if m.contains("stalled")),
        "{got:?}"
    );
}

#[test]
fn a_stalled_body_fails_at_the_idle_timeout_not_the_attempt_timeout() {
    let server = Server::start(|_| stalled());
    let (got, took) = fetch_within(idle_fetcher(&server, 300 * MS), Duration::from_secs(8));
    assert_stalled(&got);
    assert!(took >= 300 * MS, "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(server.count(), 1);
}

#[test]
fn a_stalled_body_is_retried_and_the_retry_gets_the_full_body() {
    let server = counting(vec![stalled()], ok_body);
    let fetcher = quick_retries(&server, 1)
        .with_timeout(Duration::from_secs(10))
        .with_idle_timeout(300 * MS);
    let (got, took) = fetch_within(fetcher, Duration::from_secs(8));
    assert_eq!(got.expect("retried"), b"done");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(server.count(), 2);
}

#[test]
fn frames_under_the_idle_limit_apart_keep_the_download_alive() {
    let server = Server::start(|_| paced(200 * MS, 4));
    let (got, _) = fetch_within(idle_fetcher(&server, 1000 * MS), Duration::from_secs(8));
    assert_eq!(got.expect("alive"), b"xxxx");
}

#[test]
fn a_gap_over_the_idle_limit_fails_as_stalled() {
    let server = Server::start(|_| paced(3000 * MS, 2));
    let (got, took) = fetch_within(idle_fetcher(&server, 400 * MS), Duration::from_secs(8));
    assert_stalled(&got);
    assert!(took < 2500 * MS, "{took:?}");
}

#[test]
fn a_slow_steady_download_longer_than_the_idle_limit_succeeds() {
    let server = Server::start(|_| paced(100 * MS, 15));
    let (got, took) = fetch_within(idle_fetcher(&server, 1000 * MS), Duration::from_secs(8));
    assert_eq!(got.expect("steady"), vec![b'x'; 15]);
    assert!(took >= 1500 * MS, "{took:?}");
}

#[test]
fn the_attempt_timeout_still_cuts_a_moving_download() {
    let server = Server::start(|_| paced(100 * MS, 40));
    let fetcher = fetcher_for(&server)
        .with_timeout(1500 * MS)
        .with_idle_timeout(1000 * MS);
    let (got, took) = fetch_within(fetcher, Duration::from_secs(8));
    assert!(
        matches!(&got, Err(Error::Fetch(m)) if m.contains("timed out")),
        "{got:?}"
    );
    assert!(took < Duration::from_secs(3), "{took:?}");
}

fn header_fetcher(server: &Server, header_wait: Duration) -> HttpFetcher {
    fetcher_for(server).with_header_timeout(header_wait)
}

fn assert_no_headers(got: &Result<Vec<u8>, Error>) {
    assert!(
        matches!(got, Err(Error::Fetch(m)) if m.contains("response headers")),
        "{got:?}"
    );
}

#[test]
fn a_host_that_never_sends_headers_fails_at_the_header_timeout_not_the_attempt_timeout() {
    let server = Server::start(|_| Reply::Hang);
    let (got, took) = fetch_within(header_fetcher(&server, 300 * MS), Duration::from_secs(8));
    assert_no_headers(&got);
    assert!(took >= 300 * MS, "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(server.count(), 1);
}

#[test]
fn without_a_header_timeout_a_silent_host_is_cut_only_by_the_attempt_timeout() {
    let server = Server::start(|_| Reply::Hang);
    let fetcher = fetcher_for(&server).with_timeout(1500 * MS);
    let (got, took) = fetch_within(fetcher, Duration::from_secs(8));
    assert!(
        matches!(&got, Err(Error::Fetch(m)) if m.contains("timed out")),
        "{got:?}"
    );
    assert!(took >= 1500 * MS, "{took:?}");
}

#[test]
fn a_host_that_never_sends_headers_is_retried() {
    let server = counting(vec![Reply::Hang], ok_body);
    let fetcher = quick_retries(&server, 1).with_header_timeout(300 * MS);
    let (got, took) = fetch_within(fetcher, Duration::from_secs(8));
    assert_eq!(got.expect("retried"), b"done");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_eq!(server.count(), 2);
}

#[test]
fn the_header_timeout_does_not_limit_the_body() {
    let server = Server::start(|_| paced(300 * MS, 4));
    let fetcher = header_fetcher(&server, 200 * MS).with_idle_timeout(Duration::from_secs(2));
    let (got, took) = fetch_within(fetcher, Duration::from_secs(8));
    assert_eq!(got.expect("body"), b"xxxx");
    assert!(took >= 1000 * MS, "{took:?}");
}

#[test]
fn headers_well_inside_the_header_timeout_are_taken() {
    let server = Server::start(|_| ok_body());
    let (got, _) = fetch_within(header_fetcher(&server, 3000 * MS), Duration::from_secs(8));
    assert_eq!(got.expect("answered"), b"done");
}
