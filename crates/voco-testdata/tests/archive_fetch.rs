#![cfg(feature = "fetch")]
#![allow(clippy::expect_used)]

mod common;
mod http_server;
mod tar_gz;

use std::time::{Duration, Instant};

use common::*;
use http_server::{Reply, Server};
use tar_gz::*;
use voco_testdata::{
    Cache, CacheOutcome, Error, Fetcher, HttpFetcher, LicenseAllowList, Manifest, Store, sha256_hex,
};

const MEMBER: &str = "./set/test/a/clip.wav";
const TAIL: usize = 200_000;

fn member() -> Vec<u8> {
    fixture_wav()
}

fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn tar_around(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
    let tail = noise(TAIL);
    let mut all = vec![
        ("./set/", DIRECTORY, &b""[..]),
        ("./set/test/a/", DIRECTORY, &b""[..]),
        (
            "./set/test/a/notes.txt",
            REGULAR,
            &b"not the clip, 31 bytes of text\n"[..],
        ),
    ];
    all.extend_from_slice(entries);
    all.push(("./set/test/a/after.bin", REGULAR, &tail));
    tar(&all)
}

fn archive_tar() -> Vec<u8> {
    let member = member();
    tar_around(&[(MEMBER, REGULAR, &member)])
}

fn archive() -> Vec<u8> {
    gzip(&archive_tar())
}

fn cut(archive: &[u8]) -> u64 {
    (archive.len() - TAIL * 3 / 4) as u64
}

fn manifest(url: &str, prefix_bytes: u64) -> Manifest {
    Manifest::parse(&manifest_text(&url_dataset_toml(
        "set",
        &archive_clip_toml(
            "t",
            "test/a/clip.wav",
            &sha256_hex(&member()),
            url,
            MEMBER,
            prefix_bytes,
        ),
    )))
    .expect("manifest")
}

fn archive_url(server: &Server) -> String {
    format!("{}/resources/set.tar.gz", server.url())
}

fn fetch_from(server: &Server, fetcher: &HttpFetcher, prefix: u64) -> Result<Vec<u8>, Error> {
    let manifest = manifest(&archive_url(server), prefix);
    let (dataset, clip) = manifest.clip("t").expect("clip");
    fetcher.fetch(dataset, clip)
}

fn fetch(server: &Server, prefix: u64) -> Result<Vec<u8>, Error> {
    fetch_from(server, &HttpFetcher::new(), prefix)
}

fn fetch_error(got: Result<Vec<u8>, Error>) -> String {
    match got.expect_err("expected an error") {
        Error::Fetch(message) => message,
        other => format!("not a fetch error: {other:?}"),
    }
}

fn assert_fails_with(got: Result<Vec<u8>, Error>, needle: &str) {
    let message = fetch_error(got);
    assert!(
        message.to_lowercase().contains(&needle.to_lowercase()),
        "{needle:?} not in {message:?}"
    );
}

#[test]
fn one_range_request_for_the_prefix_gives_the_member_bytes() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = Server::serving_ranges(archive);
    assert_eq!(fetch(&server, prefix).expect("fetch"), member());
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/resources/set.tar.gz");
    assert_eq!(
        seen[0].header("range"),
        Some(format!("bytes=0-{}", prefix - 1).as_str())
    );
}

#[test]
fn a_file_shorter_than_the_prefix_is_read_whole() {
    let archive = archive();
    let prefix = archive.len() as u64 + 1000;
    let server = Server::serving_ranges(archive);
    assert_eq!(fetch(&server, prefix).expect("fetch"), member());
}

#[test]
fn an_unknown_complete_length_is_accepted() {
    let archive = archive();
    let prefix = cut(&archive);
    let body = archive[..prefix as usize].to_vec();
    let server = Server::start(move |_| Reply::Partial {
        content_range: Some(format!("bytes 0-{}/*", prefix - 1)),
        body: body.clone(),
    });
    assert_eq!(fetch(&server, prefix).expect("fetch"), member());
}

#[test]
fn a_200_answer_is_refused_without_reading_the_body() {
    let server = Server::start(|_| Reply::Paced {
        length: 3000,
        pieces: vec![(Duration::from_secs(1), vec![0; 1000]); 3],
    });
    let fetcher = HttpFetcher::new()
        .with_retries(3)
        .with_retry_delay(Duration::from_millis(10));
    let started = Instant::now();
    assert_fails_with(fetch_from(&server, &fetcher, 4096), "200");
    assert!(
        started.elapsed() < Duration::from_millis(900),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn a_wrong_content_range_is_refused() {
    let archive = archive();
    let prefix = cut(&archive);
    let end = prefix - 1;
    let total = archive.len();
    let cases: Vec<(Option<String>, u64)> = vec![
        (None, end),
        (Some(format!("bytes 1-{end}/{total}")), end),
        (Some(format!("bytes 0-{}/{total}", end - 1)), end - 1),
        (Some(format!("bytes 0-{}/{total}", end + 1)), end + 1),
        (Some(format!("bytes 0-{end}/{end}")), end),
        (Some(format!("items 0-{end}/{total}")), end),
        (Some(format!("bytes */{total}")), end),
        (Some(format!("bytes 0-{end}/many")), end),
        (Some(format!("bytes 0-{end}")), end),
        (Some(format!("bytes 0-{end}/{total} junk")), end),
    ];
    for (content_range, last) in cases {
        let body = archive[..=last as usize].to_vec();
        let header = content_range.clone();
        let server = Server::start(move |_| Reply::Partial {
            content_range: header.clone(),
            body: body.clone(),
        });
        let message = fetch_error(fetch(&server, prefix));
        assert!(
            message.contains("Content-Range"),
            "{content_range:?}: {message}"
        );
        assert_eq!(server.count(), 1, "{content_range:?}");
    }
}

#[test]
fn a_whole_file_one_byte_longer_than_the_prefix_is_refused() {
    let archive = archive();
    let prefix = cut(&archive);
    let content_range = format!("bytes 0-{prefix}/{}", prefix + 1);
    let body = archive[..=prefix as usize].to_vec();
    let header = Some(content_range.clone());
    let server = Server::start(move |_| Reply::Partial {
        content_range: header.clone(),
        body: body.clone(),
    });
    let message = fetch_error(fetch(&server, prefix));
    assert!(
        message.contains("Content-Range"),
        "{content_range}: {message}"
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn a_content_range_ending_at_the_largest_u64_is_refused() {
    let archive = archive();
    let prefix = cut(&archive);
    let max = u64::MAX;
    for content_range in [format!("bytes 0-{max}/*"), format!("bytes 0-{max}/{max}")] {
        let body = archive[..prefix as usize].to_vec();
        let header = Some(content_range.clone());
        let server = Server::start(move |_| Reply::Partial {
            content_range: header.clone(),
            body: body.clone(),
        });
        let message = fetch_error(fetch(&server, prefix));
        assert!(
            message.contains("Content-Range"),
            "{content_range}: {message}"
        );
        assert_eq!(server.count(), 1, "{content_range}");
    }
}

#[test]
fn a_206_body_longer_than_the_prefix_is_refused() {
    let archive = archive();
    let prefix = cut(&archive);
    let body = archive[..prefix as usize + 10].to_vec();
    let server = Server::start(move |_| Reply::Partial {
        content_range: Some(format!("bytes 0-{}/*", prefix - 1)),
        body: body.clone(),
    });
    assert!(fetch(&server, prefix).is_err());
}

#[test]
fn a_range_request_keeps_its_range_across_a_redirect() {
    let archive = archive();
    let prefix = cut(&archive);
    let file = Server::serving_ranges(archive);
    let target = format!("{}/mirror.tar.gz", file.url());
    let front = Server::start(move |_| Reply::Redirect(302, target.clone()));
    let manifest = manifest(&format!("{}/set.tar.gz", front.url()), prefix);
    let (dataset, clip) = manifest.clip("t").expect("clip");
    assert_eq!(
        HttpFetcher::new().fetch(dataset, clip).expect("fetch"),
        member()
    );
    assert_eq!(
        file.requests()[0].header("range"),
        Some(format!("bytes=0-{}", prefix - 1).as_str())
    );
}

#[test]
fn a_plain_clip_url_sends_no_range_header() {
    let server = Server::serving(b"x".to_vec());
    let manifest = Manifest::parse(&manifest_text(&url_dataset_toml(
        "direct",
        &url_clip_toml(
            "u",
            "a.wav",
            &sha256_hex(b"x"),
            &format!("{}/a.wav", server.url()),
        ),
    )))
    .expect("manifest");
    let (dataset, clip) = manifest.clip("u").expect("clip");
    HttpFetcher::new().fetch(dataset, clip).expect("fetch");
    assert_eq!(server.requests()[0].header("range"), None);
}

fn archive_store(dir: &TempDir, server: &Server, prefix: u64) -> Store<HttpFetcher> {
    Store::new(
        manifest(&archive_url(server), prefix),
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        HttpFetcher::new(),
    )
}

#[test]
fn a_cached_member_is_a_hit_and_a_corrupted_one_is_refetched() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = Server::serving_ranges(archive);
    let dir = TempDir::new();
    let store = archive_store(&dir, &server, prefix);
    let first = store.ensure("t").expect("first");
    assert_eq!(first.outcome, CacheOutcome::Fetched);
    assert_eq!(
        store.ensure("t").expect("second").outcome,
        CacheOutcome::Hit
    );
    assert_eq!(server.count(), 1);
    std::fs::write(&first.path, b"corrupt").expect("corrupt");
    let again = store.ensure("t").expect("refetch");
    assert_eq!(again.outcome, CacheOutcome::Refetched);
    assert_eq!(server.count(), 2);
    assert_eq!(std::fs::read(&again.path).expect("read"), member());
}

#[test]
fn requests_to_one_archive_host_are_at_least_five_seconds_apart() {
    let archive = archive();
    let prefix = cut(&archive);
    let replies = std::sync::Mutex::new(0u32);
    let server = Server::start(move |r| {
        let mut n = replies.lock().expect("lock");
        *n += 1;
        if *n == 1 {
            return Reply::Status(503);
        }
        let end = prefix as usize - 1;
        assert_eq!(r.header("range"), Some(format!("bytes=0-{end}").as_str()));
        Reply::Partial {
            content_range: Some(format!("bytes 0-{end}/{}", archive.len())),
            body: archive[..=end].to_vec(),
        }
    });
    let fetcher = HttpFetcher::new()
        .with_retries(1)
        .with_retry_delay(Duration::from_millis(10));
    let started = Instant::now();
    assert_eq!(
        fetch_from(&server, &fetcher, prefix).expect("fetch"),
        member()
    );
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(server.count(), 2);
}

const GAP: Duration = Duration::from_secs(5);

fn first_refused_then_served(archive: Vec<u8>, prefix: u64) -> Server {
    let replies = std::sync::Mutex::new(0u32);
    Server::start(move |_| {
        let mut n = replies.lock().expect("lock");
        *n += 1;
        if *n == 1 {
            return Reply::Status(503);
        }
        let end = prefix as usize - 1;
        Reply::Partial {
            content_range: Some(format!("bytes 0-{end}/{}", archive.len())),
            body: archive[..=end].to_vec(),
        }
    })
}

fn arrival_gaps(server: &Server) -> Vec<Duration> {
    server
        .requests()
        .windows(2)
        .map(|w| w[1].at.duration_since(w[0].at))
        .collect()
}

#[test]
fn an_attempt_cancelled_while_waiting_its_turn_does_not_delay_the_next_request() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = first_refused_then_served(archive, prefix);
    let impatient = HttpFetcher::new()
        .with_timeout(Duration::from_secs(2))
        .with_retries(2)
        .with_retry_delay(Duration::from_millis(10));
    assert!(fetch_from(&server, &impatient, prefix).is_err());
    assert_eq!(server.count(), 1);
    assert_eq!(
        fetch_from(&server, &HttpFetcher::new(), prefix).expect("fetch"),
        member()
    );
    let gaps = arrival_gaps(&server);
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0] >= GAP, "{gaps:?}");
    assert!(gaps[0] < GAP + Duration::from_secs(1), "{gaps:?}");
}

#[test]
fn concurrent_fetches_from_one_archive_host_arrive_at_least_five_seconds_apart() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = Server::serving_ranges(archive);
    let barrier = std::sync::Barrier::new(3);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                barrier.wait();
                assert_eq!(fetch(&server, prefix).expect("fetch"), member());
            });
        }
    });
    let gaps = arrival_gaps(&server);
    assert_eq!(gaps.len(), 2);
    assert!(gaps.iter().all(|gap| *gap >= GAP), "{gaps:?}");
}

#[test]
fn a_retry_arrives_at_least_five_seconds_after_the_refused_request() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = first_refused_then_served(archive, prefix);
    let fetcher = HttpFetcher::new()
        .with_retries(1)
        .with_retry_delay(Duration::from_millis(10));
    assert_eq!(
        fetch_from(&server, &fetcher, prefix).expect("fetch"),
        member()
    );
    let gaps = arrival_gaps(&server);
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0] >= GAP, "{gaps:?}");
}

#[test]
fn a_prefix_too_short_for_the_member_fails_and_caches_nothing() {
    let archive = archive();
    let server = Server::serving_ranges(archive);
    let dir = TempDir::new();
    let store = archive_store(&dir, &server, 2000);
    match store.ensure("t") {
        Err(Error::Fetch(message)) => assert!(message.contains("too short"), "{message}"),
        other => panic!("expected a fetch error, got {other:?}"),
    }
    let manifest = manifest(&archive_url(&server), 2000);
    let (dataset, clip) = manifest.clip("t").expect("clip");
    assert!(!Cache::new(dir.path()).clip_path(dataset, clip).exists());
}

#[test]
fn a_prefix_ending_inside_the_gzip_header_is_too_short() {
    let server = Server::serving_ranges(archive());
    assert_fails_with(fetch(&server, 5), "too short");
}

#[test]
fn a_bad_tar_header_checksum_fails() {
    let mut tar = archive_tar();
    tar[600] ^= 0x01;
    let server = Server::serving_ranges(gzip(&tar));
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "checksum");
}

#[test]
fn a_missing_member_is_not_found() {
    let tar = tar_around(&[("./set/test/a/other.wav", REGULAR, &member())]);
    let server = Server::serving_ranges(gzip(&tar));
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "not found");
}

#[test]
fn a_member_that_is_not_a_regular_file_is_refused() {
    let tar = tar_around(&[(MEMBER, DIRECTORY, &b""[..])]);
    let server = Server::serving_ranges(gzip(&tar));
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "regular file");
}

#[test]
fn a_posix_member_name_is_joined_from_prefix_and_name() {
    let member = member();
    let mut h = header("a/clip.wav", member.len() as u64, REGULAR, POSIX_MAGIC);
    h[345..355].copy_from_slice(b"./set/test");
    set_checksum(&mut h);
    let mut tar = Vec::new();
    entry(&mut tar, h, &member);
    tar.resize(tar.len() + 1024, 0);
    let server = Server::serving_ranges(gzip(&tar));
    assert_eq!(fetch(&server, u64::from(u32::MAX)).expect("fetch"), member);
}

#[test]
fn a_gnu_name_ignores_the_prefix_field() {
    let member = member();
    let mut h = header(MEMBER, member.len() as u64, REGULAR, GNU_MAGIC);
    h[345..350].copy_from_slice(b"stray");
    set_checksum(&mut h);
    let mut tar = Vec::new();
    entry(&mut tar, h, &member);
    tar.resize(tar.len() + 1024, 0);
    let server = Server::serving_ranges(gzip(&tar));
    assert_eq!(fetch(&server, u64::from(u32::MAX)).expect("fetch"), member);
}

#[test]
fn a_base_256_size_is_refused() {
    let mut h = header("./set/big.bin", 0, REGULAR, GNU_MAGIC);
    h[124..136].copy_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10, 0]);
    set_checksum(&mut h);
    let mut tar = Vec::new();
    entry(&mut tar, h, &[]);
    tar.resize(tar.len() + 1024, 0);
    let server = Server::serving_ranges(gzip(&tar));
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "size");
}

#[test]
fn optional_gzip_header_fields_are_skipped() {
    let tar = archive_tar();
    let variants = [
        Gzip {
            extra: Some(b"AB\x04\x00wxyz".to_vec()),
            ..Gzip::default()
        },
        Gzip {
            name: Some(b"set.tar".to_vec()),
            ..Gzip::default()
        },
        Gzip {
            comment: Some(b"a comment".to_vec()),
            ..Gzip::default()
        },
        Gzip {
            header_crc: true,
            ..Gzip::default()
        },
        Gzip {
            extra: Some(vec![7; 300]),
            name: Some(b"set.tar".to_vec()),
            comment: Some(b"c".to_vec()),
            header_crc: true,
            ..Gzip::default()
        },
        Gzip {
            extra: Some(Vec::new()),
            name: Some(Vec::new()),
            comment: Some(Vec::new()),
            ..Gzip::default()
        },
    ];
    for (i, gz) in variants.iter().enumerate() {
        let server = Server::serving_ranges(gz.wrap(&tar));
        assert_eq!(
            fetch(&server, u64::from(u32::MAX)).expect("fetch"),
            member(),
            "variant {i}"
        );
    }
}

#[test]
fn a_wrong_gzip_header_crc_fails() {
    let mut gz = Gzip {
        header_crc: true,
        ..Gzip::default()
    }
    .wrap(&archive_tar());
    gz[10] ^= 0xff;
    let server = Server::serving_ranges(gz);
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "gzip");
}

#[test]
fn a_bad_gzip_header_fails() {
    let tar = archive_tar();
    let variants = [
        Gzip {
            magic: Some([0x1f, 0x8c]),
            ..Gzip::default()
        },
        Gzip {
            method: Some(7),
            ..Gzip::default()
        },
        Gzip {
            flags: Some(0x20),
            ..Gzip::default()
        },
        Gzip {
            flags: Some(0x80),
            ..Gzip::default()
        },
    ];
    for (i, gz) in variants.iter().enumerate() {
        let server = Server::serving_ranges(gz.wrap(&tar));
        assert_fails_with(fetch(&server, u64::from(u32::MAX)), "gzip");
        assert_eq!(server.count(), 1, "variant {i}");
    }
}

#[test]
fn a_gzip_name_without_its_terminator_is_too_short() {
    let mut gz = Gzip {
        name: Some(vec![b'n'; 100]),
        ..Gzip::default()
    }
    .header();
    gz.truncate(60);
    let server = Server::serving_ranges(gz);
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "too short");
}

#[test]
fn corrupt_deflate_data_fails_without_panicking() {
    let mut gz = archive();
    gz[10] = 0xff;
    gz[11] = 0xff;
    let server = Server::serving_ranges(gz);
    assert_fails_with(fetch(&server, u64::from(u32::MAX)), "deflate");
}

const HEADER_WAIT: Duration = Duration::from_secs(1);

fn first_request_hangs(archive: Vec<u8>, prefix: u64) -> Server {
    let seen = std::sync::Mutex::new(0u32);
    Server::start(move |_| {
        let mut n = seen.lock().expect("lock");
        *n += 1;
        if *n == 1 {
            return Reply::Hang;
        }
        let end = prefix as usize - 1;
        Reply::Partial {
            content_range: Some(format!("bytes 0-{end}/{}", archive.len())),
            body: archive[..=end].to_vec(),
        }
    })
}

#[test]
fn a_host_that_never_answers_gives_up_its_turn_after_the_header_wait_and_is_stamped_then() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = first_request_hangs(archive, prefix);
    let fetcher = HttpFetcher::new().with_header_timeout(HEADER_WAIT);
    let started = Instant::now();
    assert_fails_with(fetch_from(&server, &fetcher, prefix), "response headers");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        fetch_from(&server, &fetcher, prefix).expect("fetch"),
        member()
    );
    let gaps = arrival_gaps(&server);
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0] >= HEADER_WAIT + GAP, "{gaps:?}");
    assert!(
        gaps[0] < HEADER_WAIT + GAP + Duration::from_secs(2),
        "{gaps:?}"
    );
}

#[test]
fn a_host_that_never_answers_does_not_hold_up_the_requests_queued_behind_it() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = first_request_hangs(archive, prefix);
    let fetcher = HttpFetcher::new().with_header_timeout(HEADER_WAIT);
    let barrier = std::sync::Barrier::new(2);
    let started = Instant::now();
    let results: Vec<_> = std::thread::scope(|s| {
        let both: Vec<_> = (0..2)
            .map(|_| {
                s.spawn(|| {
                    barrier.wait();
                    fetch_from(&server, &fetcher, prefix)
                })
            })
            .collect();
        both.into_iter().map(|h| h.join().expect("join")).collect()
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|r| r.is_err()).count(), 1);
    assert!(
        started.elapsed() >= HEADER_WAIT + GAP,
        "{:?}",
        started.elapsed()
    );
    assert!(
        started.elapsed() < Duration::from_secs(12),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(server.count(), 2);
}

#[test]
fn without_a_header_timeout_a_silent_host_holds_its_turn_until_the_attempt_ends() {
    let archive = archive();
    let prefix = cut(&archive);
    let server = first_request_hangs(archive, prefix);
    let fetcher = HttpFetcher::new().with_timeout(HEADER_WAIT + Duration::from_secs(1));
    assert_fails_with(fetch_from(&server, &fetcher, prefix), "timed out");
    assert_eq!(
        fetch_from(&server, &HttpFetcher::new(), prefix).expect("fetch"),
        member()
    );
    let gaps = arrival_gaps(&server);
    assert!(
        gaps[0] >= HEADER_WAIT + Duration::from_secs(1) + GAP,
        "{gaps:?}"
    );
}
