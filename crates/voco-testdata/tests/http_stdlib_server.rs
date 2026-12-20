#![cfg(all(feature = "fetch", unix))]
#![allow(clippy::expect_used)]

mod common;
mod tar_gz;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use common::*;
use tar_gz::*;
use voco_testdata::{Error, Fetcher, HttpFetcher, Manifest, sha256_hex};

const MEMBER: &str = "./set/a/clip.wav";
const TAIL: usize = 200_000;
const FIXED_LEN: usize = 1000;

struct PythonServer {
    child: Child,
    port: u16,
    root: PathBuf,
}

impl PythonServer {
    fn start(files: &[(&str, &[u8])]) -> Option<Self> {
        let python_ok = Command::new("python3")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !python_ok {
            eprintln!("skipped: python3 is not on PATH");
            return None;
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "stdlib-server-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).expect("root");
        for (name, bytes) in files {
            std::fs::write(root.join(name), bytes).expect("file");
        }
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/range_server.py");
        let mut child = Command::new("python3")
            .arg("-B")
            .arg(script)
            .arg(&root)
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn python3");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("port line");
        let port = line.trim().parse().expect("port");
        Some(Self { child, port, root })
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn log(&self) -> Vec<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .write_all(b"GET /_log HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .expect("write");
        let mut raw = String::new();
        stream.read_to_string(&mut raw).expect("read");
        let (_, body) = raw.split_once("\r\n\r\n").expect("body");
        body.lines()
            .filter(|line| !line.starts_with("/_log "))
            .map(str::to_owned)
            .collect()
    }

    fn hits(&self, path: &str) -> usize {
        self.log()
            .iter()
            .filter(|line| line.split(' ').next() == Some(path))
            .count()
    }
}

impl Drop for PythonServer {
    fn drop(&mut self) {
        let group = format!("-{}", self.child.id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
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

fn plain_manifest(url: &str) -> Manifest {
    let clip = format!(
        "\n[[dataset.clip]]\nid = \"c\"\npath = \"clips/c.bin\"\nurl = \"{url}\"\nsha256 = \"{}\"\nsample_rate = 16000\n",
        sha256_hex(b"x")
    );
    Manifest::parse(&manifest_text(&url_dataset_toml("set", &clip))).expect("manifest")
}

fn archive_manifest(url: &str, member: &[u8], prefix_bytes: u64) -> Manifest {
    Manifest::parse(&manifest_text(&url_dataset_toml(
        "set",
        &archive_clip_toml(
            "c",
            "a/clip.wav",
            &sha256_hex(member),
            url,
            MEMBER,
            prefix_bytes,
        ),
    )))
    .expect("manifest")
}

fn fetch(fetcher: &HttpFetcher, manifest: &Manifest) -> Result<Vec<u8>, Error> {
    let (dataset, clip) = manifest.clip("c").expect("clip");
    fetcher.fetch(dataset, clip)
}

fn fetch_url(fetcher: &HttpFetcher, url: &str) -> Result<Vec<u8>, Error> {
    fetch(fetcher, &plain_manifest(url))
}

fn fetch_message(result: Result<Vec<u8>, Error>) -> String {
    match result.expect_err("must fail") {
        Error::Fetch(message) => message,
        other => format!("not a fetch error: {other:?}"),
    }
}

fn fixed() -> Vec<u8> {
    noise(FIXED_LEN)
}

fn archive(member: &[u8]) -> Vec<u8> {
    let tail = noise(TAIL);
    gzip(&tar(&[
        ("./set/", DIRECTORY, &b""[..]),
        ("./set/a/", DIRECTORY, &b""[..]),
        (MEMBER, REGULAR, member),
        ("./set/a/after.bin", REGULAR, &tail),
    ]))
}

#[test]
fn a_plain_get_returns_the_whole_file() {
    let Some(server) = PythonServer::start(&[("fixed.bin", &fixed())]) else {
        return;
    };
    let got = fetch_url(&HttpFetcher::new(), &server.url("/files/fixed.bin")).expect("fetch");
    assert_eq!(got, fixed());
}

#[test]
fn a_prefix_request_gets_a_206_and_the_member_comes_out() {
    let member = fixture_wav();
    let archive = archive(&member);
    let prefix = (archive.len() - TAIL * 3 / 4) as u64;
    let Some(server) = PythonServer::start(&[("set.tar.gz", &archive)]) else {
        return;
    };
    let manifest = archive_manifest(&server.url("/files/set.tar.gz"), &member, prefix);
    assert_eq!(
        fetch(&HttpFetcher::new(), &manifest).expect("fetch"),
        member
    );
    assert_eq!(
        server.log(),
        [format!("/files/set.tar.gz bytes=0-{}", prefix - 1)]
    );
}

#[test]
fn a_prefix_longer_than_the_file_is_served_whole_and_still_extracts() {
    let member = fixture_wav();
    let archive = archive(&member);
    let Some(server) = PythonServer::start(&[("set.tar.gz", &archive)]) else {
        return;
    };
    let manifest = archive_manifest(&server.url("/files/set.tar.gz"), &member, 1 << 40);
    assert_eq!(
        fetch(&HttpFetcher::new(), &manifest).expect("fetch"),
        member
    );
}

#[test]
fn moved_permanently_and_found_are_followed() {
    let Some(server) = PythonServer::start(&[("fixed.bin", &fixed())]) else {
        return;
    };
    for code in [301, 302] {
        let url = server.url(&format!("/moved/{code}/fixed.bin"));
        let got = fetch_url(&HttpFetcher::new(), &url).expect("fetch");
        assert_eq!(got, fixed(), "{code}");
    }
    assert_eq!(server.hits("/files/fixed.bin"), 2);
}

#[test]
fn a_chain_of_exactly_the_cap_is_followed_and_one_more_is_refused() {
    let Some(server) = PythonServer::start(&[("fixed.bin", &fixed())]) else {
        return;
    };
    let fetcher = HttpFetcher::new().with_max_redirects(3);
    let got = fetch_url(&fetcher, &server.url("/chain/2/fixed.bin")).expect("3 hops");
    assert_eq!(got, fixed());
    let message = fetch_message(fetch_url(&fetcher, &server.url("/chain/3/fixed.bin")));
    assert!(message.contains("redirect"), "{message}");
}

#[test]
fn a_redirect_loop_is_cut_off_by_the_cap() {
    let Some(server) = PythonServer::start(&[]) else {
        return;
    };
    let fetcher = HttpFetcher::new().with_max_redirects(4);
    let message = fetch_message(fetch_url(&fetcher, &server.url("/loop")));
    assert!(message.contains("redirect"), "{message}");
    assert_eq!(server.hits("/loop"), 5);
}

#[test]
fn a_404_is_an_error_naming_the_status_and_is_not_retried() {
    let Some(server) = PythonServer::start(&[]) else {
        return;
    };
    let message = fetch_message(fetch_url(&HttpFetcher::new(), &server.url("/files/absent")));
    assert!(message.contains("404"), "{message}");
    assert_eq!(server.hits("/files/absent"), 1);
}

#[test]
fn the_size_cap_accepts_the_exact_length_and_refuses_one_byte_less() {
    let Some(server) = PythonServer::start(&[("fixed.bin", &fixed())]) else {
        return;
    };
    let url = server.url("/files/fixed.bin");
    let at = HttpFetcher::new().with_max_bytes(FIXED_LEN as u64);
    assert_eq!(fetch_url(&at, &url).expect("at the cap"), fixed());
    let under = HttpFetcher::new().with_max_bytes(FIXED_LEN as u64 - 1);
    let message = fetch_message(fetch_url(&under, &url));
    assert!(message.contains("limit"), "{message}");
}
