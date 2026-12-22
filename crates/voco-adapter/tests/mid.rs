#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Peer, PeerIo, mid_caps};
use futures::stream::BoxStream;
use futures::{StreamExt, stream};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};
use voco_adapter::{AdapterMid, AdapterOptions};
use voco_core::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, Mid, MidInput, MidOutput,
    SpecId, TextKind, ToolCall, ToolResult, TurnId, Usage,
};
use voco_wire::Encoder;

const TIMEOUT: Duration = Duration::from_millis(500);
const MS: Duration = Duration::from_millis(1);
const GUARD: Duration = Duration::from_secs(600);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    timeout(GUARD, body).await.expect("the test must not hang")
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(TIMEOUT)
        .exit_grace(Duration::from_millis(50))
}

fn backend_message(result: Result<impl std::fmt::Debug, Error>) -> String {
    match result {
        Err(Error::Backend(message)) => message,
        other => panic!("expected a backend error, got {other:?}"),
    }
}

fn mid_input(items: Vec<MidInput>) -> BoxStream<'static, Event<MidInput>> {
    let events: Vec<_> = items
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(TurnId(7), seq, kind))
        .collect();
    stream::iter(events).boxed()
}

fn final_text(text: &str) -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: text.into(),
        speculative: false,
    }
}

fn peer_replying_after(delay: Duration) -> Peer {
    Peer::new(move |_, mut io: PeerIo| async move {
        sleep(delay).await;
        io.hello("mid", mid_caps()).await;
        io.reader.until("end").await;
    })
}

#[tokio::test(start_paused = true)]
async fn capabilities_come_from_the_handshake() {
    guarded(async {
        let mid = AdapterMid::start(peer_replying_after(Duration::ZERO), options())
            .await
            .unwrap();
        assert_eq!(
            mid.capabilities(),
            Capabilities::default().takes_text(true).emits_text(true)
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_handshake_reply_just_under_the_timeout_is_accepted() {
    guarded(async {
        let started = AdapterMid::start(peer_replying_after(TIMEOUT - MS), options()).await;
        assert!(started.is_ok());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_handshake_reply_at_the_timeout_is_a_timeout() {
    guarded(async {
        let message = backend_message(
            AdapterMid::start(peer_replying_after(TIMEOUT), options())
                .await
                .map(|_| ()),
        );
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_handshake_reply_over_the_timeout_is_a_timeout() {
    guarded(async {
        let message = backend_message(
            AdapterMid::start(peer_replying_after(TIMEOUT + MS), options())
                .await
                .map(|_| ()),
        );
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

fn peer_replying_after_end(delay: Duration) -> Peer {
    Peer::new(move |_, mut io: PeerIo| async move {
        if io.hello("mid", mid_caps()).await.is_none() || io.reader.until("end").await.is_none() {
            return;
        }
        sleep(delay).await;
        io.writer
            .line(r#"{"v":1,"stage":"mid","turn_id":0,"seq":0,"kind":{"type":"text_delta","text":"hi"}}"#)
            .await;
    })
}

async fn run_to_the_end(peer: Peer) -> Vec<Result<Event<MidOutput>, Error>> {
    let mid = AdapterMid::start(peer, options()).await.unwrap();
    mid.run(stream::empty().boxed(), CancelToken::new())
        .collect()
        .await
}

#[tokio::test(start_paused = true)]
async fn an_answer_just_under_the_timeout_after_the_input_ends_is_accepted() {
    guarded(async {
        let events = run_to_the_end(peer_replying_after_end(TIMEOUT - MS)).await;
        assert_eq!(
            events,
            vec![Ok(Event::new(
                TurnId(0),
                0,
                MidOutput::TextDelta { text: "hi".into() }
            ))]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_at_the_timeout_after_the_input_ends_is_a_timeout() {
    guarded(async {
        let events = run_to_the_end(peer_replying_after_end(TIMEOUT)).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_over_the_timeout_after_the_input_ends_is_a_timeout() {
    guarded(async {
        let events = run_to_the_end(peer_replying_after_end(TIMEOUT + MS)).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_silent_child_does_not_time_out_while_input_is_still_flowing() {
    guarded(async {
        let mid = AdapterMid::start(peer_replying_after(Duration::ZERO), options())
            .await
            .unwrap();
        let input = stream::iter(0..3)
            .then(|seq| async move {
                sleep(TIMEOUT * 2).await;
                Event::new(TurnId(7), seq, final_text("hi"))
            })
            .boxed();
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        assert!(events.is_empty(), "{events:?}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn every_mid_output_survives_the_wire() {
    guarded(async {
        let samples: Vec<f32> = (0..4800).map(|i| f32::from_bits(0x3f00_0000 ^ i)).collect();
        let script = [
            MidOutput::TextDelta {
                text: "h\u{e9}llo \"w\"\n\u{1}".into(),
            },
            MidOutput::AudioFrame {
                frame: AudioFrame::new(samples, 24_000),
            },
            MidOutput::ToolCall(ToolCall::new(
                "call_1".into(),
                "weather".into(),
                r#"{"city":"Zürich"}"#.into(),
            )),
            MidOutput::Error {
                message: "rate limited".into(),
            },
            MidOutput::Done {
                usage: Usage::new(3, u64::MAX),
            },
        ];
        let expected: Vec<_> = script
            .iter()
            .cloned()
            .zip(0..)
            .map(|(kind, seq)| Event::new(TurnId(u64::MAX), seq, kind))
            .collect();
        let encoded: Vec<_> = {
            let mut encoder = Encoder::new();
            expected
                .iter()
                .map(|event| encoder.encode(event).unwrap())
                .collect()
        };
        let peer = Peer::new(move |_, mut io: PeerIo| {
            let encoded = encoded.clone();
            async move {
                if io.hello("mid", mid_caps()).await.is_none()
                    || io.reader.until("end").await.is_none()
                {
                    return;
                }
                for item in encoded {
                    io.writer.line(&item.json).await;
                    if let Some(frame) = item.audio {
                        io.writer.samples(&frame.samples).await;
                    }
                }
            }
        });
        let events = run_to_the_end(peer).await;
        assert_eq!(events, expected.into_iter().map(Ok).collect::<Vec<_>>());
    })
    .await;
}

fn recording_peer(seen: oneshot::Sender<Vec<serde_json::Value>>) -> Peer {
    let seen = Arc::new(Mutex::new(Some(seen)));
    Peer::new(move |n, mut io: PeerIo| {
        let seen = seen.clone();
        async move {
            io.hello("mid", mid_caps()).await;
            if n == 0 {
                return;
            }
            let mut messages = Vec::new();
            while let Some((mut message, samples)) = io.reader.recv().await {
                let end = message["type"] == "end";
                if let Some(samples) = samples {
                    message["samples_seen"] = json!(samples.len());
                    message["first_bits"] = json!(samples[0].to_bits());
                }
                messages.push(message);
                if end {
                    break;
                }
            }
            if let Some(tx) = seen.lock().unwrap().take() {
                let _ = tx.send(messages);
            }
        }
    })
}

#[tokio::test(start_paused = true)]
async fn mid_input_is_sent_as_its_wire_messages_and_end() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let mid = AdapterMid::start(recording_peer(tx), options())
            .await
            .unwrap();
        let first_bits = 0.5_f32.to_bits();
        let input = mid_input(vec![
            MidInput::UserText {
                kind: TextKind::Partial,
                text: "a\"b \u{e9}".into(),
                speculative: true,
            },
            final_text("done"),
            MidInput::UserAudio {
                frame: AudioFrame::new(vec![0.5; 160], 16_000),
            },
            MidInput::UserAudio {
                frame: AudioFrame::new(vec![0.5; 80], 8_000),
            },
            MidInput::Interrupted {
                heard_text: "so far".into(),
            },
            MidInput::ToolResult(ToolResult::new("call_1".into(), "sunny".into())),
        ]);
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(
            rx.await.unwrap(),
            vec![
                json!({"v": 1, "type": "user_text", "turn_id": 7, "seq": 0,
                    "text_kind": "partial", "text": "a\"b \u{e9}", "speculative": true}),
                json!({"v": 1, "type": "user_text", "turn_id": 7, "seq": 1,
                    "text_kind": "final", "text": "done", "speculative": false}),
                json!({"v": 1, "type": "user_audio", "turn_id": 7, "seq": 2,
                    "audio": {"id": 0, "sample_rate": 16000, "samples": 160},
                    "samples_seen": 160, "first_bits": first_bits}),
                json!({"v": 1, "type": "user_audio", "turn_id": 7, "seq": 3,
                    "audio": {"id": 1, "sample_rate": 8000, "samples": 80},
                    "samples_seen": 80, "first_bits": first_bits}),
                json!({"v": 1, "type": "interrupted", "turn_id": 7, "seq": 4,
                    "heard_text": "so far"}),
                json!({"v": 1, "type": "tool_result", "turn_id": 7, "seq": 5,
                    "id": "call_1", "output": "sunny"}),
                json!({"v": 1, "type": "end"}),
            ]
        );
    })
    .await;
}

fn streaming_peer(cancelled_at: oneshot::Sender<(Instant, serde_json::Value)>) -> Peer {
    let cancelled_at = Arc::new(Mutex::new(Some(cancelled_at)));
    Peer::new(move |n, io: PeerIo| {
        let cancelled_at = cancelled_at.clone();
        async move {
            let mut io = io;
            io.hello("mid", mid_caps()).await;
            if n == 0 {
                return;
            }
            let PeerIo {
                mut reader,
                mut writer,
            } = io;
            if reader.until("user_text").await.is_none() {
                return;
            }
            let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
            tokio::spawn(async move {
                if let Some(message) = reader.until("cancel").await
                    && let Some(tx) = cancelled_at.lock().unwrap().take()
                {
                    let _ = tx.send((Instant::now(), message));
                }
                let _ = stop_tx.send(());
            });
            let mut seq = 0;
            while stop_rx.try_recv().is_err() {
                writer
                    .line(&format!(
                        r#"{{"v":1,"stage":"mid","turn_id":7,"seq":{seq},"kind":{{"type":"text_delta","text":"w "}}}}"#
                    ))
                    .await;
                seq += 1;
                sleep(Duration::from_millis(10)).await;
            }
        }
    })
}

async fn text_then_cancel(input_cancel: Option<MidInput>) -> (Instant, Instant, serde_json::Value) {
    let (tx, rx) = oneshot::channel();
    let mid = AdapterMid::start(streaming_peer(tx), options())
        .await
        .unwrap();
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    input_tx
        .unbounded_send(Event::new(TurnId(7), 0, final_text("long")))
        .unwrap();
    let cancel = CancelToken::new();
    let mut events = mid.run(input_rx.boxed(), cancel.clone());
    for _ in 0..3 {
        assert!(matches!(
            events.next().await,
            Some(Ok(Event {
                kind: MidOutput::TextDelta { .. },
                ..
            }))
        ));
    }
    let cancelled = Instant::now();
    match input_cancel {
        Some(message) => input_tx
            .unbounded_send(Event::new(TurnId(7), 1, message))
            .unwrap(),
        None => cancel.cancel(),
    }
    while let Some(event) = events.next().await {
        assert!(event.is_ok());
        assert!(cancelled.elapsed() < Duration::from_millis(100));
    }
    let ended = Instant::now();
    let (received, message) = rx.await.unwrap();
    (cancelled, received.max(ended), message)
}

#[tokio::test(start_paused = true)]
async fn a_cancel_token_ends_the_text_and_sends_cancel_within_100_ms() {
    guarded(async {
        let (cancelled, done, message) = text_then_cancel(None).await;
        assert!(done - cancelled < Duration::from_millis(100));
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_turn_cancel_input_ends_the_text_and_is_forwarded() {
    guarded(async {
        let cancel = MidInput::Cancel(CancelTarget::Turn(TurnId(7)));
        let (cancelled, done, message) = text_then_cancel(Some(cancel)).await;
        assert!(done - cancelled < Duration::from_millis(100));
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_turn_cancel_input_names_the_turn_it_targets_not_the_event_turn() {
    guarded(async {
        let cancel = MidInput::Cancel(CancelTarget::Turn(TurnId(9)));
        let (_, _, message) = text_then_cancel(Some(cancel)).await;
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 9}));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_spec_cancel_input_ends_the_text_and_names_the_speculation() {
    guarded(async {
        let cancel = MidInput::Cancel(CancelTarget::Spec(SpecId(3)));
        let (cancelled, done, message) = text_then_cancel(Some(cancel)).await;
        assert!(done - cancelled < Duration::from_millis(100));
        assert_eq!(message, json!({"v": 1, "type": "cancel", "spec_id": 3}));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_hello_for_the_wrong_role_is_refused() {
    guarded(async {
        for role in ["tts", "stt"] {
            let peer = Peer::new(move |_, mut io: PeerIo| async move {
                io.reader.recv().await;
                io.writer
                    .send(json!({"v": 1, "type": "hello", "role": role, "capabilities": {}}))
                    .await;
            });
            let message = backend_message(AdapterMid::start(peer, options()).await.map(|_| ()));
            assert!(message.contains("role"), "{role}: {message}");
            assert!(message.contains("expected role mid"), "{role}: {message}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_parent_says_hello_for_the_mid_role() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let peer = Peer::new(move |_, mut io: PeerIo| {
            let tx = tx.clone();
            async move {
                if let Some((hello, _)) = io.reader.recv().await
                    && let Some(tx) = tx.lock().unwrap().take()
                {
                    let _ = tx.send(hello);
                }
                io.writer
                    .send(json!({"v": 1, "type": "hello", "role": "mid", "capabilities": {}}))
                    .await;
            }
        });
        AdapterMid::start(peer, options()).await.unwrap();
        assert_eq!(
            rx.await.unwrap(),
            json!({"v": 1, "type": "hello", "role": "mid"})
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_event_for_another_stage_ends_the_run_with_an_error() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            if io.hello("mid", mid_caps()).await.is_none() || io.reader.until("end").await.is_none()
            {
                return;
            }
            io.writer
                .line(r#"{"v":1,"stage":"tts","turn_id":0,"seq":0,"kind":{"type":"done"}}"#)
                .await;
        });
        let events = run_to_the_end(peer).await;
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("stage"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_unknown_mid_event_kind_ends_the_run_with_an_error() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            if io.hello("mid", mid_caps()).await.is_none() || io.reader.until("end").await.is_none()
            {
                return;
            }
            io.writer
                .line(r#"{"v":1,"stage":"mid","turn_id":0,"seq":0,"kind":{"type":"thinking"}}"#)
                .await;
        });
        let events = run_to_the_end(peer).await;
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("unknown mid event kind"), "{message}");
    })
    .await;
}

const QUEUE_CAP: usize = 64 * 1024;
const MORE_THAN_THE_PIPE: usize = 1 << 18;

fn text_line_len(seq: u64, text: &str) -> usize {
    json!({"v": 1, "type": "user_text", "turn_id": 7, "seq": seq,
        "text_kind": "final", "text": text, "speculative": false})
    .to_string()
    .len()
        + 1
}

fn text(seq: u64, body: String) -> Event<MidInput> {
    Event::new(TurnId(7), seq, final_text(&body))
}

fn texts_totalling(first_seq: u64, total: usize) -> Vec<Event<MidInput>> {
    let mut events = Vec::new();
    let mut left = total;
    let mut seq = first_seq;
    while left > 0 {
        let empty = text_line_len(seq, "");
        let line = if left >= 1024 + 2 * empty { 1024 } else { left };
        assert!(line >= empty, "no line of {line} bytes for seq {seq}");
        let body = "a".repeat(line - empty);
        assert_eq!(text_line_len(seq, &body), line);
        events.push(text(seq, body));
        left -= line;
        seq += 1;
    }
    events
}

fn counted(
    events: Vec<Event<MidInput>>,
    taken: Arc<AtomicUsize>,
) -> BoxStream<'static, Event<MidInput>> {
    stream::iter(events)
        .inspect(move |_| {
            taken.fetch_add(1, Ordering::SeqCst);
        })
        .chain(stream::pending())
        .boxed()
}

fn stalled_peer() -> Peer {
    Peer::new(|_, mut io: PeerIo| async move {
        io.hello("mid", mid_caps()).await;
        std::future::pending::<()>().await;
    })
}

async fn probes_taken_after_queueing(queued: usize) -> usize {
    let mid = AdapterMid::start(stalled_peer(), options()).await.unwrap();
    let fill = texts_totalling(1, queued);
    let first_probe = 1 + fill.len() as u64;
    let mut events = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
    let offered = 1 + fill.len();
    events.extend(fill);
    events.push(text(first_probe, "probe".into()));
    events.push(text(first_probe + 1, "probe".into()));
    let taken = Arc::new(AtomicUsize::new(0));
    let cancel = CancelToken::new();
    let run = tokio::spawn(
        mid.run(counted(events, taken.clone()), cancel.clone())
            .collect::<Vec<_>>(),
    );
    sleep(Duration::from_secs(1)).await;
    let taken = taken.load(Ordering::SeqCst);
    assert!(!run.is_finished());
    cancel.cancel();
    assert!(run.await.unwrap().is_empty());
    assert!(taken >= offered, "took {taken} of the {offered} fill items");
    taken - offered
}

#[tokio::test(start_paused = true)]
async fn read_ahead_stops_when_the_queue_is_exactly_at_the_cap() {
    guarded(async {
        assert_eq!(probes_taken_after_queueing(QUEUE_CAP).await, 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn read_ahead_stops_when_the_queue_is_one_byte_over_the_cap() {
    guarded(async {
        assert_eq!(probes_taken_after_queueing(QUEUE_CAP + 1).await, 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn read_ahead_goes_on_while_the_queue_is_one_byte_under_the_cap() {
    guarded(async {
        assert_eq!(probes_taken_after_queueing(QUEUE_CAP - 1).await, 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_cancel_input_behind_a_blocked_write_ends_the_run() {
    guarded(async {
        let mid = AdapterMid::start(stalled_peer(), options()).await.unwrap();
        let input = stream::iter(vec![
            text(0, "x".repeat(MORE_THAN_THE_PIPE)),
            Event::new(
                TurnId(7),
                1,
                MidInput::Cancel(CancelTarget::Turn(TurnId(7))),
            ),
        ])
        .chain(stream::pending())
        .boxed();
        let begun = Instant::now();
        let events: Vec<_> = mid.run(input, CancelToken::new()).collect().await;
        assert!(events.is_empty(), "{events:?}");
        assert!(begun.elapsed() < Duration::from_millis(100));
    })
    .await;
}

fn delta_line(seq: u64) -> String {
    format!(
        r#"{{"v":1,"stage":"mid","turn_id":0,"seq":{seq},"kind":{{"type":"text_delta","text":"hi"}}}}"#
    )
}

/// After `end`, writes one event, waits `gap`, writes `rest` more and closes.
fn peer_writing_after_a_gap(gap: Duration, rest: u64) -> Peer {
    Peer::new(move |_, mut io: PeerIo| async move {
        if io.hello("mid", mid_caps()).await.is_none() || io.reader.until("end").await.is_none() {
            return;
        }
        io.writer.line(&delta_line(0)).await;
        sleep(gap).await;
        for seq in 1..=rest {
            io.writer.line(&delta_line(seq)).await;
        }
        io.writer.close().await;
    })
}

async fn seqs_with_a_pause_after_the_first(peer: Peer, pause: Duration) -> Vec<Result<u64, Error>> {
    let mid = AdapterMid::start(peer, options()).await.unwrap();
    let mut events = mid.run(stream::empty().boxed(), CancelToken::new());
    let first = events.next().await.unwrap();
    sleep(pause).await;
    std::iter::once(first)
        .chain(events.collect::<Vec<_>>().await)
        .map(|event| event.map(|event| event.seq))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_consumer_that_pauses_after_an_event_loses_nothing_the_child_wrote() {
    guarded(async {
        for pause in [TIMEOUT - MS, TIMEOUT, TIMEOUT + MS, TIMEOUT * 10] {
            for rest in [1, 2, 7, 40] {
                let peer = peer_writing_after_a_gap(Duration::ZERO, rest);
                let seqs = seqs_with_a_pause_after_the_first(peer, pause).await;
                let all: Vec<_> = (0..=rest).map(Ok).collect();
                assert_eq!(seqs, all, "pause {pause:?}, rest {rest}");
            }
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_child_has_the_whole_timeout_from_when_a_slow_consumer_polls_again() {
    guarded(async {
        let pause = TIMEOUT * 3;
        for (gap, in_time) in [
            (pause + TIMEOUT - MS, true),
            (pause + TIMEOUT, false),
            (pause + TIMEOUT + MS, false),
        ] {
            let peer = peer_writing_after_a_gap(gap, 1);
            let seqs = seqs_with_a_pause_after_the_first(peer, pause).await;
            if in_time {
                assert_eq!(seqs, vec![Ok(0), Ok(1)], "gap {gap:?}");
            } else {
                assert_eq!(seqs.len(), 2, "gap {gap:?}: {seqs:?}");
                let message = backend_message(seqs.into_iter().nth(1).unwrap());
                assert!(message.contains("timed out"), "{message}");
            }
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_silent_child_times_out_one_timeout_after_a_slow_consumer_polls_again() {
    guarded(async {
        let mid = AdapterMid::start(peer_writing_after_a_gap(TIMEOUT * 100, 0), options())
            .await
            .unwrap();
        let mut events = mid.run(stream::empty().boxed(), CancelToken::new());
        assert!(events.next().await.unwrap().is_ok());
        sleep(TIMEOUT * 3).await;
        let polled = Instant::now();
        let message = backend_message(events.next().await.unwrap());
        assert!(message.contains("timed out"), "{message}");
        let waited = Instant::now() - polled;
        assert!(
            waited >= TIMEOUT && waited < TIMEOUT + MS * 20,
            "{waited:?}"
        );
    })
    .await;
}

/// The consumer starts waiting for the answer to `end`, looks away, and
/// comes back long after the timeout.
async fn answer_to_an_abandoned_poll(delay: Duration) -> Result<Event<MidOutput>, Error> {
    let mid = AdapterMid::start(peer_replying_after_end(delay), options())
        .await
        .unwrap();
    let mut events = mid.run(stream::empty().boxed(), CancelToken::new());
    assert!(timeout(MS, events.next()).await.is_err());
    sleep(TIMEOUT * 5).await;
    events.next().await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn an_answer_in_time_is_delivered_however_late_the_consumer_takes_it() {
    guarded(async {
        let event = answer_to_an_abandoned_poll(TIMEOUT - MS).await;
        assert!(event.is_ok(), "{event:?}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_is_a_timeout_even_if_the_consumer_takes_it_later_still() {
    guarded(async {
        for delay in [TIMEOUT, TIMEOUT + MS] {
            let message = backend_message(answer_to_an_abandoned_poll(delay).await);
            assert!(message.contains("timed out"), "{delay:?}: {message}");
        }
    })
    .await;
}
