#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Peer, PeerIo, mid_caps};
use futures::{SinkExt, StreamExt, stream};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use voco_adapter::{AdapterMid, AdapterOptions, WebSocketLaunch};
use voco_core::{
    CancelToken, Error, Event, Mid, MidInput, MidOutput, TextKind, ToolResult, TurnId,
};
use voco_wire::MAX_LINE_BYTES;

const GUARD: Duration = Duration::from_secs(60);

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_secs(10))
        .exit_grace(Duration::from_millis(50))
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    UserText,
    Interrupted,
    ToolResult,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::UserText, Kind::Interrupted, Kind::ToolResult];

    fn name(self) -> &'static str {
        match self {
            Kind::UserText => "user_text",
            Kind::Interrupted => "interrupted",
            Kind::ToolResult => "tool_result",
        }
    }

    fn input(self, text: &str) -> MidInput {
        match self {
            Kind::UserText => MidInput::UserText {
                kind: TextKind::Final,
                text: text.into(),
                speculative: false,
            },
            Kind::Interrupted => MidInput::Interrupted {
                heard_text: text.into(),
            },
            Kind::ToolResult => MidInput::ToolResult(ToolResult::new("call-1".into(), text.into())),
        }
    }

    fn line(self, text: &str) -> String {
        match self {
            Kind::UserText => json!({"v": 1, "type": "user_text", "turn_id": 7, "seq": 0,
                "text_kind": "final", "text": text, "speculative": false}),
            Kind::Interrupted => json!({"v": 1, "type": "interrupted", "turn_id": 7, "seq": 0,
                "heard_text": text}),
            Kind::ToolResult => json!({"v": 1, "type": "tool_result", "turn_id": 7, "seq": 0,
                "id": "call-1", "output": text}),
        }
        .to_string()
    }

    /// ASCII text that makes the message `delta` bytes away from the limit.
    fn text_for(self, line_len: usize) -> String {
        "a".repeat(line_len - self.line("").len())
    }
}

fn event(seq: u64, kind: MidInput) -> Event<MidInput> {
    Event::new(TurnId(7), seq, kind)
}

struct Outcome {
    results: Vec<Result<Event<MidOutput>, Error>>,
    lines: Vec<String>,
}

/// A child that records every line it reads, as it would read it, and ends
/// quietly when it gets `end`.
fn recording_child(lines: Arc<Mutex<Vec<String>>>) -> Peer {
    Peer::new(move |_, mut io: PeerIo| {
        let lines = lines.clone();
        async move {
            if io.hello("mid", mid_caps()).await.is_none() {
                return;
            }
            while let Some(line) = io.reader.raw_line().await {
                let end = line.contains(r#""type":"end""#);
                lines.lock().unwrap().push(line);
                if end {
                    return;
                }
            }
        }
    })
}

async fn run(inputs: Vec<MidInput>) -> Outcome {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let mid = AdapterMid::start(recording_child(lines.clone()), options())
        .await
        .unwrap();
    let events: Vec<_> = inputs
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| event(seq, kind))
        .collect();
    let results = tokio::time::timeout(
        GUARD,
        mid.run(stream::iter(events).boxed(), CancelToken::new())
            .collect::<Vec<_>>(),
    )
    .await
    .expect("the run must not hang");
    let lines = lines.lock().unwrap().clone();
    Outcome { results, lines }
}

fn backend_message(results: &[Result<Event<MidOutput>, Error>]) -> String {
    match results {
        [Err(Error::Backend(message))] => message.clone(),
        other => panic!("expected one backend error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_line_exactly_at_the_limit_reaches_the_child() {
    for kind in Kind::ALL {
        let text = kind.text_for(MAX_LINE_BYTES);
        let out = run(vec![kind.input(&text)]).await;
        assert!(out.results.is_empty(), "{kind:?}: {:?}", out.results);
        assert_eq!(out.lines.len(), 2, "{kind:?}: the line, end");
        let sent = &out.lines[0];
        assert_eq!(sent.len(), MAX_LINE_BYTES, "{kind:?}");
        let sent: Value = serde_json::from_str(sent).unwrap();
        let expected: Value = serde_json::from_str(&kind.line(&text)).unwrap();
        assert!(sent == expected, "{kind:?}: the line differs");
    }
}

#[tokio::test]
async fn a_line_one_byte_under_the_limit_reaches_the_child() {
    for kind in Kind::ALL {
        let text = kind.text_for(MAX_LINE_BYTES - 1);
        let out = run(vec![kind.input(&text)]).await;
        assert!(out.results.is_empty(), "{kind:?}: {:?}", out.results);
        assert_eq!(out.lines[0].len(), MAX_LINE_BYTES - 1, "{kind:?}");
    }
}

#[tokio::test]
async fn a_line_one_byte_over_the_limit_fails_the_run_naming_type_length_and_limit() {
    for kind in Kind::ALL {
        let text = kind.text_for(MAX_LINE_BYTES + 1);
        let out = run(vec![kind.input(&text)]).await;
        let message = backend_message(&out.results);
        assert!(message.starts_with("adapter: "), "{kind:?}: {message}");
        assert!(message.contains(kind.name()), "{kind:?}: {message}");
        assert!(
            message.contains(&(MAX_LINE_BYTES + 1).to_string()),
            "{kind:?}: {message}"
        );
        assert!(
            message.contains(&MAX_LINE_BYTES.to_string()),
            "{kind:?}: {message}"
        );
    }
}

#[tokio::test]
async fn a_line_far_over_the_limit_reports_its_own_length() {
    let text = "a".repeat(3 * MAX_LINE_BYTES);
    let out = run(vec![Kind::ToolResult.input(&text)]).await;
    let message = backend_message(&out.results);
    let len = Kind::ToolResult.line(&text).len();
    assert!(message.contains(&len.to_string()), "{message}");
}

#[tokio::test]
async fn the_over_long_line_is_never_written_to_the_child() {
    for kind in Kind::ALL {
        let text = kind.text_for(MAX_LINE_BYTES + 1);
        let out = run(vec![kind.input(&text)]).await;
        assert!(out.results.iter().all(Result::is_err));
        assert!(
            out.lines.iter().all(|line| line.len() <= MAX_LINE_BYTES),
            "{kind:?}: the child got a line of {} bytes",
            out.lines.iter().map(String::len).max().unwrap_or(0)
        );
        assert!(
            out.lines.iter().all(|line| !line.contains(kind.name())),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn nothing_after_the_over_long_line_is_written() {
    let text = Kind::UserText.text_for(MAX_LINE_BYTES + 1);
    let out = run(vec![
        Kind::UserText.input("before"),
        Kind::UserText.input(&text),
        Kind::UserText.input("after"),
    ])
    .await;
    assert!(out.results.iter().any(Result::is_err));
    let kinds: Vec<Value> = out
        .lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(kinds.iter().any(|m| m["text"] == "before"));
    assert!(kinds.iter().all(|m| m["text"] != "after"));
}

#[tokio::test]
async fn the_length_counts_bytes_not_characters() {
    let base = Kind::UserText.line("").len();
    let chars = (MAX_LINE_BYTES - base) / 2;
    let pad = MAX_LINE_BYTES - base - 2 * chars;
    let at: String = "a".repeat(pad) + &"\u{e9}".repeat(chars);
    assert_eq!(Kind::UserText.line(&at).len(), MAX_LINE_BYTES);
    assert!(at.chars().count() < MAX_LINE_BYTES - base);
    let out = run(vec![Kind::UserText.input(&at)]).await;
    assert!(out.results.is_empty(), "{:?}", out.results);

    let over = at + "a";
    let out = run(vec![Kind::UserText.input(&over)]).await;
    assert_eq!(backend_message(&out.results).matches("adapter").count(), 1);
}

#[tokio::test]
async fn the_length_counts_the_escaped_text() {
    let base = Kind::UserText.line("").len();
    let quotes = (MAX_LINE_BYTES - base) / 2;
    let at = "\"".repeat(quotes) + &"a".repeat(MAX_LINE_BYTES - base - 2 * quotes);
    assert_eq!(Kind::UserText.line(&at).len(), MAX_LINE_BYTES);
    assert!(at.len() < MAX_LINE_BYTES - base + 1);
    assert!(
        run(vec![Kind::UserText.input(&at)])
            .await
            .results
            .is_empty()
    );
    let over = at + "\"";
    let out = run(vec![Kind::UserText.input(&over)]).await;
    assert!(backend_message(&out.results).contains("user_text"));
}

#[tokio::test]
async fn a_partial_user_text_is_held_to_the_limit_too() {
    let text = Kind::UserText.text_for(MAX_LINE_BYTES + 1);
    let out = run(vec![MidInput::UserText {
        kind: TextKind::Partial,
        text,
        speculative: true,
    }])
    .await;
    assert!(backend_message(&out.results).contains("user_text"));
}

#[tokio::test]
async fn a_websocket_backend_still_gets_a_long_line_whole() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let Ok(mut ws) = accept_async(stream).await else {
                    return;
                };
                while let Some(Ok(message)) = ws.next().await {
                    let Message::Text(text) = message else {
                        continue;
                    };
                    let value: Value = serde_json::from_str(text.as_str()).unwrap();
                    match value["type"].as_str() {
                        Some("hello") => {
                            let reply = json!({"v": 1, "type": "hello", "role": "mid",
                                "capabilities": mid_caps()});
                            let _ = ws.send(Message::text(reply.to_string())).await;
                        }
                        Some("user_text") => {
                            if let Some(tx) = tx.lock().unwrap().take() {
                                let _ = tx.send(text.as_str().len());
                            }
                        }
                        Some("end") => {
                            let _ = ws.close(None).await;
                            return;
                        }
                        _ => {}
                    }
                }
            });
        }
    });
    let mid = AdapterMid::start(WebSocketLaunch::new(format!("ws://{addr}")), options())
        .await
        .unwrap();
    let text = Kind::UserText.text_for(MAX_LINE_BYTES + 1000);
    let events = stream::iter(vec![event(0, Kind::UserText.input(&text))]).boxed();
    let results: Vec<_> = tokio::time::timeout(
        GUARD,
        mid.run(events, CancelToken::new()).collect::<Vec<_>>(),
    )
    .await
    .expect("the run must not hang");
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(rx.await.unwrap(), MAX_LINE_BYTES + 1000);
}
