#![cfg(unix)]
#![allow(clippy::expect_used)]

mod common;

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use common::*;
use voco_core::{Event, MidOutput, Usage};
use voco_mid_openai_compat::{DEFAULT_MAX_EVENT_BYTES, OpenAiCompatConfig, OpenAiCompatMid};

const KEY: &str = "sk-test";
const MODEL: &str = "gpt-test";
const USER_TEXT: &str = "hello there";

struct Peer {
    child: Child,
    port: u16,
}

impl Peer {
    fn start(
        scenario: &str,
        params: &str,
        chunking: &str,
        eol: &str,
        extra: &[&str],
    ) -> Option<Self> {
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
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/peer.py");
        let mut child = Command::new("python3")
            .arg("-B")
            .arg(script)
            .args(["--scenario", scenario, "--params", params])
            .args(["--chunking", chunking, "--eol", eol])
            .args(["--api-key", KEY])
            .args(["--model", MODEL, "--user-text", USER_TEXT])
            .args(extra)
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn python3");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("port line");
        let port = line.trim().parse().expect("port");
        Some(Self { child, port })
    }

    fn reply(deltas: &str, input: u64, output: u64) -> Option<Self> {
        let params = format!(r#"{{"deltas": {deltas}, "input": {input}, "output": {output}}}"#);
        Self::start("reply", &params, "event", "lf", &[])
    }

    fn config(&self) -> OpenAiCompatConfig {
        OpenAiCompatConfig::new(format!("http://127.0.0.1:{}/v1", self.port), MODEL).api_key(KEY)
    }

    fn mid(&self) -> OpenAiCompatMid {
        OpenAiCompatMid::new(self.config()).expect("build")
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let group = format!("-{}", self.child.id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
        let _ = self.child.wait();
    }
}

fn error_text(out: &[Out]) -> String {
    out.iter()
        .find_map(|e| match e {
            Ok(Event {
                kind: MidOutput::Error { message },
                ..
            }) => Some(message.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn peer_accepts_the_documented_request() {
    let Some(peer) = Peer::start(
        "reply",
        r#"{"deltas": ["ok"], "input": 11, "output": 7}"#,
        "event",
        "lf",
        &["--system", "be brief"],
    ) else {
        return;
    };
    let config = peer.config().system("be brief");
    let out = collect(&OpenAiCompatMid::new(config).expect("build"), USER_TEXT).await;
    assert_eq!(error_count(&out), 0, "{}", error_text(&out));
    assert_eq!(texts(&out), ["ok"]);
    assert_eq!(usage_of(&out), Some(Usage::new(11, 7)));
}

#[tokio::test]
async fn request_without_system_is_accepted() {
    let Some(peer) = Peer::start(
        "reply",
        r#"{"deltas": ["ok"], "input": 1, "output": 1}"#,
        "event",
        "lf",
        &[],
    ) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(error_count(&out), 0, "{}", error_text(&out));
    assert_eq!(usage_of(&out), Some(Usage::new(1, 1)));
}

#[tokio::test]
async fn peer_rejects_a_wrong_header() {
    let Some(peer) = Peer::reply(r#"["ok"]"#, 1, 1) else {
        return;
    };
    let config = peer.config().api_key("wrong-key");
    let out = collect(&OpenAiCompatMid::new(config).expect("build"), USER_TEXT).await;
    assert_eq!(out.len(), 1);
    let message = error_text(&out);
    assert!(message.contains("400"), "{message}");
    assert!(
        message.contains("authorization header must be Bearer"),
        "{message}"
    );
    assert!(usage_of(&out).is_none());
}

#[tokio::test]
async fn peer_rejects_a_wrong_key_and_a_wrong_user_text() {
    let Some(peer) = Peer::reply(r#"["ok"]"#, 1, 1) else {
        return;
    };
    let wrong_key = OpenAiCompatMid::new(peer.config().api_key("other")).expect("build");
    let message = error_text(&collect(&wrong_key, USER_TEXT).await);
    assert!(message.contains("authorization"), "{message}");
    let message = error_text(&collect(&peer.mid(), "something else").await);
    assert!(message.contains("messages"), "{message}");
}

#[tokio::test]
async fn deltas_in_order_with_hand_written_seq() {
    let Some(peer) = Peer::reply(r#"["Hel", "lo", " wörld"]"#, 3, 4) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(texts(&out), ["Hel", "lo", " w\u{f6}rld"]);
    let seqs: Vec<u64> = out.iter().map(|e| e.as_ref().expect("ok").seq).collect();
    assert_eq!(seqs, [0, 1, 2, 3]);
    assert_eq!(usage_of(&out), Some(Usage::new(3, 4)));
}

#[tokio::test]
async fn usage_boundaries_come_through_as_written() {
    let cases: [(u64, u64); 5] = [
        (5, 0),
        (0, 9),
        (0, 0),
        (u64::from(u32::MAX), u64::from(u32::MAX)),
        (1, u64::from(u32::MAX) + 1),
    ];
    for (input, output) in cases {
        let Some(peer) = Peer::reply(r#"["a"]"#, input, output) else {
            return;
        };
        let out = collect(&peer.mid(), USER_TEXT).await;
        assert_eq!(error_count(&out), 0, "{input} {output}");
        assert_eq!(
            usage_of(&out),
            Some(Usage::new(input, output)),
            "{input} {output}"
        );
    }
}

#[tokio::test]
async fn usage_riding_on_the_finish_chunk_is_read() {
    let Some(peer) = Peer::start(
        "reply",
        r#"{"deltas": ["a"], "input": 4, "output": 1, "usage": "with_finish"}"#,
        "event",
        "lf",
        &[],
    ) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(usage_of(&out), Some(Usage::new(4, 1)));
}

#[tokio::test]
async fn no_usage_chunk_reports_zero_usage_as_the_existing_tests_document() {
    let Some(peer) = Peer::start(
        "reply",
        r#"{"deltas": ["a"], "input": 4, "output": 1, "usage": "none"}"#,
        "event",
        "lf",
        &[],
    ) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(usage_of(&out), Some(Usage::default()));
}

#[tokio::test]
async fn chunk_boundaries_and_line_ends_never_change_the_result() {
    let params = r#"{"deltas": ["Hel", "lö", " 世界"], "input": 6, "output": 8}"#;
    for eol in ["lf", "crlf"] {
        for chunking in ["event", "byte", "prefix", "char"] {
            let Some(peer) = Peer::start("reply", params, chunking, eol, &[]) else {
                return;
            };
            let out = collect(&peer.mid(), USER_TEXT).await;
            let label = format!("{eol} {chunking}");
            assert_eq!(error_count(&out), 0, "{label}: {}", error_text(&out));
            assert_eq!(
                texts(&out),
                ["Hel", "l\u{f6}", " \u{4e16}\u{754c}"],
                "{label}"
            );
            assert_eq!(usage_of(&out), Some(Usage::new(6, 8)), "{label}");
        }
    }
}

#[tokio::test]
async fn blank_lines_and_comment_lines_between_events_are_ignored() {
    let params = r#"{"deltas": ["a", "b"], "input": 2, "output": 2, "keepalive": true}"#;
    for eol in ["lf", "crlf"] {
        let Some(peer) = Peer::start("reply", params, "event", eol, &[]) else {
            return;
        };
        let out = collect(&peer.mid(), USER_TEXT).await;
        assert_eq!(error_count(&out), 0, "{eol}");
        assert_eq!(texts(&out), ["a", "b"], "{eol}");
        assert_eq!(usage_of(&out), Some(Usage::new(2, 2)), "{eol}");
    }
}

#[tokio::test]
async fn error_chunk_mid_stream_gives_those_deltas_then_one_error() {
    let Some(peer) = Peer::start(
        "error",
        r#"{"deltas": ["a", "b"], "input": 2, "output": 2}"#,
        "event",
        "lf",
        &[],
    ) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(texts(&out), ["a", "b"]);
    assert_eq!(out.len(), 3);
    assert_eq!(error_text(&out), "server_error: The server had an error");
    assert!(usage_of(&out).is_none());
}

#[tokio::test]
async fn connection_closed_before_done_gives_the_deltas_then_one_error() {
    let Some(peer) = Peer::start(
        "truncated",
        r#"{"deltas": ["a"], "input": 2, "output": 2}"#,
        "event",
        "lf",
        &[],
    ) else {
        return;
    };
    let out = collect(&peer.mid(), USER_TEXT).await;
    assert_eq!(texts(&out), ["a"]);
    assert_eq!(error_count(&out), 1);
    assert!(usage_of(&out).is_none());
}

#[tokio::test]
async fn a_data_line_at_and_under_the_limit_passes_and_one_over_fails() {
    assert_eq!(DEFAULT_MAX_EVENT_BYTES, 1 << 20);
    let limit = 1usize << 20;
    for (len, passes) in [(limit - 1, true), (limit, true), (limit + 1, false)] {
        let params = format!(r#"{{"line_len": {len}}}"#);
        let Some(peer) = Peer::start("big", &params, "bulk", "lf", &[]) else {
            return;
        };
        let out = collect(&peer.mid(), USER_TEXT).await;
        if passes {
            assert_eq!(error_count(&out), 0, "{len}: {}", error_text(&out));
            assert_eq!(texts(&out).concat().len(), len - 79, "{len}");
            assert_eq!(usage_of(&out), Some(Usage::default()), "{len}");
        } else {
            assert_eq!(error_count(&out), 1, "{len}");
            assert!(texts(&out).is_empty(), "{len}");
            assert!(usage_of(&out).is_none(), "{len}");
        }
    }
}
