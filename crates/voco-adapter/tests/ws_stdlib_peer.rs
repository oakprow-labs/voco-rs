//! The WebSocket client transport against a server written from RFC 6455 in
//! the Python standard library (`fixtures/ws_peer.py`), which shares no code
//! with tokio-tungstenite. The peer checks every frame the adapter sends
//! against the RFC and reports what it saw; the expectations below are
//! written by hand from the RFC and from the wire format in `voco-wire`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use futures::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::time::timeout;
use voco_adapter::{AdapterMid, AdapterOptions, AdapterStt, AdapterTts, WebSocketLaunch};
use voco_core::{
    AudioFrame, CancelToken, Error, Event, Mid, MidInput, MidOutput, Stt, SttEvent, TextKind, Tts,
    TtsInput, TtsOutput, TurnId, Usage,
};

const GUARD: Duration = Duration::from_secs(30);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    timeout(GUARD, body).await.expect("the test must not hang")
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_secs(5))
        .exit_grace(Duration::from_millis(50))
}

struct PeerProc {
    child: Child,
    port: u16,
    stdout: Option<BufReader<ChildStdout>>,
}

impl PeerProc {
    fn start(role: &str, scenario: &str, sessions: u32) -> Option<Self> {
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
        let script =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ws_peer.py");
        let mut child = Command::new("python3")
            .arg("-B")
            .arg(script)
            .args([role, scenario, &sessions.to_string()])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn python3");
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut line = String::new();
        stdout.read_line(&mut line).expect("port line");
        let port = line.trim().parse().expect("port");
        Some(Self {
            child,
            port,
            stdout: Some(stdout),
        })
    }

    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn launch(&self) -> WebSocketLaunch {
        WebSocketLaunch::new(self.url())
    }

    /// The peer's report for each session it served, once it has served them all.
    async fn sessions(mut self) -> Vec<Session> {
        let mut stdout = self.stdout.take().expect("stdout");
        let text = tokio::task::spawn_blocking(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).expect("report");
            text
        })
        .await
        .expect("join");
        let reports: Vec<Value> = serde_json::from_str(&text).expect("report is JSON");
        reports.into_iter().map(Session).collect()
    }
}

impl Drop for PeerProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Session(Value);

impl Session {
    /// What the peer found wrong in the adapter's handshake and frames.
    fn assert_clean(&self) {
        assert_eq!(self.0["violations"], json!([]), "{}", self.0);
        for frame in self.0["frames"].as_array().unwrap() {
            assert_eq!(frame["masked"], true, "{frame}");
            if frame["op"].as_u64().unwrap() < 8 {
                assert_eq!(frame["fin"], true, "the adapter never fragments: {frame}");
            }
        }
    }

    fn messages(&self) -> Vec<Value> {
        self.0["messages"].as_array().unwrap().clone()
    }

    fn frames_with_op(&self, op: u64) -> Vec<(u64, u64)> {
        self.0["frames"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["op"] == op)
            .map(|f| (f["len"].as_u64().unwrap(), f["form"].as_u64().unwrap()))
            .collect()
    }
}

fn hello(role: &str) -> Value {
    json!({"text": {"v": 1, "type": "hello", "role": role}})
}

fn end() -> Value {
    json!({"text": {"v": 1, "type": "end"}})
}

fn audio_line(id: u64, samples: u64) -> Value {
    json!({"text": {"v": 1, "type": "audio",
        "audio": {"id": id, "sample_rate": 16000, "samples": samples}}})
}

fn samples(count: usize, value: f32) -> AudioFrame {
    AudioFrame::new(vec![value; count], 16_000)
}

fn binary(bytes: u64, first: f64) -> Value {
    json!({"binary_len": bytes, "first": first, "uniform": true})
}

fn partial(seq: u64, text: &str) -> Event<SttEvent> {
    Event::new(
        TurnId(0),
        seq,
        SttEvent::Partial {
            text: text.into(),
            stable_prefix_len: 0,
        },
    )
}

fn final_cafe() -> Event<SttEvent> {
    Event::new(
        TurnId(0),
        9,
        SttEvent::Final {
            text: "caf\u{e9}".into(),
            start_ms: 0,
            end_ms: 10,
        },
    )
}

async fn stt_run(peer: &PeerProc, frames: Vec<AudioFrame>) -> Vec<Result<Event<SttEvent>, Error>> {
    let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
    stt.run(stream::iter(frames).boxed(), CancelToken::new())
        .collect()
        .await
}

fn tts_text(seq: u64, delta: &str) -> Event<TtsInput> {
    Event::new(
        TurnId(7),
        seq,
        TtsInput::Text {
            delta: delta.into(),
        },
    )
}

fn tts_done_events() -> Vec<Result<Event<TtsOutput>, Error>> {
    vec![
        Ok(Event::new(
            TurnId(7),
            0,
            TtsOutput::Audio {
                frame: samples(4, 0.25),
                covers_text_range: 0..1,
            },
        )),
        Ok(Event::new(TurnId(7), 1, TtsOutput::Done)),
    ]
}

#[tokio::test]
async fn an_stt_turn_over_the_peer_ends_cleanly_with_the_hand_written_events() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        let frames = vec![samples(4, 0.5), samples(4, 0.25), samples(4, -0.5)];
        let events = stt_run(&peer, frames).await;
        assert_eq!(
            events,
            vec![
                Ok(partial(0, "w1")),
                Ok(partial(1, "w2")),
                Ok(partial(2, "w3")),
                Ok(final_cafe()),
            ]
        );
        let sessions = peer.sessions().await;
        let run = &sessions[1];
        run.assert_clean();
        assert_eq!(
            run.messages(),
            vec![
                hello("stt"),
                audio_line(0, 4),
                binary(16, 0.5),
                audio_line(1, 4),
                binary(16, 0.25),
                audio_line(2, 4),
                binary(16, -0.5),
                end(),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_probe_and_the_run_each_pass_the_rfc_handshake_with_their_own_key() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        stt_run(&peer, vec![samples(4, 0.5)]).await;
        let sessions = peer.sessions().await;
        sessions[0].assert_clean();
        sessions[1].assert_clean();
        let (a, b) = (&sessions[0].0["key"], &sessions[1].0["key"]);
        assert!(a.as_str().is_some_and(|k| k.len() == 24), "{a}");
        assert_ne!(a, b, "two connections must not share a Sec-WebSocket-Key");
        assert_eq!(sessions[0].messages(), vec![hello("stt")]);
    })
    .await;
}

#[tokio::test]
async fn a_tts_turn_over_the_peer_sends_text_and_flush_and_reads_audio_and_done() {
    let Some(peer) = PeerProc::start("tts", "plain", 2) else {
        return;
    };
    guarded(async {
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![
            tts_text(0, "a\"b"),
            Event::new(TurnId(7), 1, TtsInput::Flush),
        ])
        .boxed();
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        assert_eq!(events, tts_done_events());
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(
            sessions[1].messages(),
            vec![
                hello("tts"),
                json!({"text": {"v": 1, "type": "text", "turn_id": 7, "seq": 0, "delta": "a\"b"}}),
                json!({"text": {"v": 1, "type": "flush", "turn_id": 7, "seq": 1}}),
                end(),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_mid_turn_over_the_peer_sends_text_and_end_and_reads_the_events() {
    let Some(peer) = PeerProc::start("mid", "plain", 2) else {
        return;
    };
    guarded(async {
        let mid = AdapterMid::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![Event::new(
            TurnId(7),
            0,
            MidInput::UserText {
                kind: TextKind::Final,
                text: "a\"b".into(),
                speculative: false,
            },
        )])
        .boxed();
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        assert_eq!(
            events,
            vec![
                Ok(Event::new(
                    TurnId(7),
                    0,
                    MidOutput::TextDelta {
                        text: "h\u{e9}".into()
                    }
                )),
                Ok(Event::new(
                    TurnId(7),
                    1,
                    MidOutput::Done {
                        usage: Usage::new(1, 2)
                    }
                )),
            ]
        );
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(
            sessions[1].messages(),
            vec![
                hello("mid"),
                json!({"text": {"v": 1, "type": "user_text", "turn_id": 7, "seq": 0,
                    "text_kind": "final", "text": "a\"b", "speculative": false}}),
                end(),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_ping_from_the_peer_gets_a_pong_with_its_payload_and_the_session_continues() {
    let Some(peer) = PeerProc::start("stt", "ping", 2) else {
        return;
    };
    guarded(async {
        let events = stt_run(&peer, vec![samples(4, 0.5)]).await;
        assert_eq!(events, vec![Ok(partial(0, "w1")), Ok(final_cafe())]);
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(sessions[1].0["pongs"], json!(["hb"]));
    })
    .await;
}

#[tokio::test]
async fn a_message_fragmented_inside_a_character_with_a_ping_between_is_reassembled() {
    let Some(peer) = PeerProc::start("stt", "fragment", 2) else {
        return;
    };
    guarded(async {
        let events = stt_run(&peer, vec![samples(4, 0.5)]).await;
        assert_eq!(events, vec![Ok(partial(0, "w1")), Ok(final_cafe())]);
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(sessions[1].0["pongs"], json!(["mid"]));
    })
    .await;
}

#[tokio::test]
async fn text_lengths_around_each_length_encoding_switch_use_the_shortest_form() {
    let Some(peer) = PeerProc::start("tts", "plain", 2) else {
        return;
    };
    guarded(async {
        let overhead = r#"{"v":1,"type":"text","turn_id":7,"seq":0,"delta":""}"#.len();
        let targets = [125usize, 126, 127, 65_535, 65_536, 65_537];
        let mut input: Vec<_> = targets
            .iter()
            .zip(0..)
            .map(|(&total, seq)| tts_text(seq, &"a".repeat(total - overhead)))
            .collect();
        input.push(Event::new(TurnId(7), 6, TtsInput::Flush));
        let tts = AdapterTts::start(peer.launch(), options()).await.unwrap();
        let events: Vec<_> = tts
            .run(stream::iter(input).boxed(), CancelToken::new())
            .collect()
            .await;
        assert!(events.iter().all(Result::is_ok), "{events:?}");
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        let big: Vec<_> = sessions[1]
            .frames_with_op(1)
            .into_iter()
            .filter(|(len, _)| *len >= 125)
            .collect();
        assert_eq!(
            big,
            vec![
                (125, 7),
                (126, 16),
                (127, 16),
                (65_535, 16),
                (65_536, 64),
                (65_537, 64)
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn binary_audio_lengths_around_each_length_encoding_switch_arrive_intact() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        let counts = [31usize, 32, 16_383, 16_384];
        let frames = counts.iter().map(|&n| samples(n, 0.5)).collect();
        let events = stt_run(&peer, frames).await;
        assert_eq!(events.len(), 5, "{events:?}");
        assert_eq!(events.last(), Some(&Ok(final_cafe())));
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(
            sessions[1].frames_with_op(2),
            vec![(124, 7), (128, 16), (65_532, 16), (65_536, 64)]
        );
        let binaries: Vec<_> = sessions[1]
            .messages()
            .into_iter()
            .filter(|m| m.get("binary_len").is_some())
            .collect();
        let expected: Vec<_> = counts.iter().map(|&n| binary(4 * n as u64, 0.5)).collect();
        assert_eq!(binaries, expected);
    })
    .await;
}

#[tokio::test]
async fn an_abrupt_tcp_close_ends_the_run_with_an_error() {
    let Some(peer) = PeerProc::start("stt", "abrupt", 2) else {
        return;
    };
    guarded(async {
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![samples(4, 0.5)])
            .chain(stream::pending())
            .boxed();
        let events: Vec<_> = stt.run(input, CancelToken::new()).collect().await;
        match events.last() {
            Some(Err(Error::Backend(message))) => {
                assert!(message.starts_with("adapter: "), "{message}")
            }
            other => panic!("expected a backend error, got {other:?}"),
        }
    })
    .await;
}

#[tokio::test]
async fn a_handshake_answered_with_a_non_101_status_or_a_wrong_accept_is_refused() {
    guarded(async {
        for scenario in ["status400", "status200", "badaccept"] {
            let Some(peer) = PeerProc::start("stt", scenario, 1) else {
                return;
            };
            let launch = peer.launch();
            let result = AdapterStt::start(launch, options()).await.map(|_| ());
            let Err(Error::Backend(message)) = result else {
                panic!("{scenario}: expected a backend error, got {result:?}");
            };
            assert!(
                message.starts_with(&format!("adapter: connecting to {}", peer.url())),
                "{scenario}: {message}"
            );
            let sessions = peer.sessions().await;
            assert_eq!(sessions[0].0["violations"], json!([]), "{scenario}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_close_from_the_peer_is_answered_with_one_close_of_the_same_code() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        let events = stt_run(&peer, vec![samples(4, 0.5)]).await;
        assert_eq!(events, vec![Ok(partial(0, "w1")), Ok(final_cafe())]);
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(sessions[1].frames_with_op(8).len(), 1, "{}", sessions[1].0);
        assert_eq!(sessions[1].0["close_code"], 1000);
    })
    .await;
}

#[tokio::test]
async fn the_probe_the_client_ends_is_closed_with_a_close_frame() {
    let Some(peer) = PeerProc::start("stt", "plain", 1) else {
        return;
    };
    guarded(async {
        let _stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let sessions = peer.sessions().await;
        sessions[0].assert_clean();
        assert_eq!(sessions[0].frames_with_op(8).len(), 1, "{}", sessions[0].0);
    })
    .await;
}

#[tokio::test]
async fn a_run_dropped_by_the_client_is_closed_with_a_close_frame() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![samples(4, 0.5)])
            .chain(stream::pending())
            .boxed();
        let mut events = stt.run(input, CancelToken::new());
        assert_eq!(events.next().await, Some(Ok(partial(0, "w1"))));
        drop(events);
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(sessions[1].frames_with_op(8).len(), 1, "{}", sessions[1].0);
    })
    .await;
}

#[tokio::test]
async fn a_cancelled_run_sends_the_cancel_message_and_then_a_close_frame() {
    let Some(peer) = PeerProc::start("stt", "plain", 2) else {
        return;
    };
    guarded(async {
        let stt = AdapterStt::start(peer.launch(), options()).await.unwrap();
        let input = stream::iter(vec![samples(4, 0.5)])
            .chain(stream::pending())
            .boxed();
        let cancel = CancelToken::new();
        let mut events = stt.run(input, cancel.clone());
        assert_eq!(events.next().await, Some(Ok(partial(0, "w1"))));
        cancel.cancel();
        assert_eq!(events.next().await, None);
        let sessions = peer.sessions().await;
        sessions[1].assert_clean();
        assert_eq!(sessions[1].frames_with_op(8).len(), 1, "{}", sessions[1].0);
        let last = sessions[1].messages().pop().unwrap();
        assert_eq!(last["text"]["type"], "cancel", "{last}");
    })
    .await;
}

#[tokio::test]
async fn a_wss_url_is_refused_because_only_ws_is_served() {
    guarded(async {
        let launch = WebSocketLaunch::new("wss://127.0.0.1:9");
        let result = AdapterStt::start(launch, options()).await.map(|_| ());
        let Err(Error::Backend(message)) = result else {
            panic!("expected a backend error, got {result:?}");
        };
        assert!(
            message.starts_with("adapter: connecting to wss://127.0.0.1:9"),
            "{message}"
        );
    })
    .await;
}
