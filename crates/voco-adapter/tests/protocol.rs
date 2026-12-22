#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Peer, PeerIo, stt_caps, tts_caps};
use futures::{StreamExt, stream};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep};
use voco_adapter::{AdapterOptions, AdapterStt, AdapterTts};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, Stt, SttEvent, Tts, TtsInput, TtsOutput,
    TurnId,
};
use voco_wire::Encoder;

const TIMEOUT: Duration = Duration::from_millis(500);
const MS: Duration = Duration::from_millis(1);
const GUARD: Duration = Duration::from_secs(600);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    tokio::time::timeout(GUARD, body)
        .await
        .expect("the test must not hang")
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

fn tts_input(items: Vec<TtsInput>) -> futures::stream::BoxStream<'static, Event<TtsInput>> {
    let events: Vec<_> = items
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(TurnId(7), seq, kind))
        .collect();
    stream::iter(events).boxed()
}

fn stt_peer_replying_after(delay: Duration) -> Peer {
    Peer::new(move |_, mut io: PeerIo| async move {
        sleep(delay).await;
        io.hello("stt", stt_caps()).await;
        io.reader.until("end").await;
    })
}

#[tokio::test(start_paused = true)]
async fn capabilities_come_from_the_handshake() {
    guarded(async {
        let stt = AdapterStt::start(stt_peer_replying_after(Duration::ZERO), options())
            .await
            .unwrap();
        assert_eq!(
            stt.capabilities(),
            Capabilities::default()
                .takes_audio(true)
                .emits_text(true)
                .sample_rates(vec![16000])
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_handshake_reply_just_under_the_timeout_is_accepted() {
    guarded(async {
        let started = AdapterStt::start(stt_peer_replying_after(TIMEOUT - MS), options()).await;
        assert!(started.is_ok());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_handshake_reply_at_the_timeout_is_a_timeout() {
    guarded(async {
        let message = backend_message(
            AdapterStt::start(stt_peer_replying_after(TIMEOUT), options())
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
            AdapterStt::start(stt_peer_replying_after(TIMEOUT + MS), options())
                .await
                .map(|_| ()),
        );
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_never_answers_times_out_exactly_at_the_timeout() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            io.reader.until("never").await;
        });
        let begun = Instant::now();
        let message = backend_message(AdapterStt::start(peer, options()).await.map(|_| ()));
        assert!(message.contains("timed out"), "{message}");
        assert_eq!(begun.elapsed(), TIMEOUT);
    })
    .await;
}

fn stt_peer_final_after_end(delay: Duration) -> Peer {
    Peer::new(move |_, mut io: PeerIo| async move {
        if io.hello("stt", stt_caps()).await.is_none() || io.reader.until("end").await.is_none() {
            return;
        }
        sleep(delay).await;
        io.writer
            .line(r#"{"v":1,"stage":"stt","turn_id":0,"seq":0,"kind":{"type":"final","text":"hi","start_ms":0,"end_ms":10}}"#)
            .await;
    })
}

async fn stt_run(peer: Peer) -> Vec<Result<Event<SttEvent>, Error>> {
    let stt = AdapterStt::start(peer, options()).await.unwrap();
    stt.run(stream::empty().boxed(), CancelToken::new())
        .collect()
        .await
}

#[tokio::test(start_paused = true)]
async fn an_answer_just_under_the_timeout_after_the_input_ends_is_accepted() {
    guarded(async {
        let events = stt_run(stt_peer_final_after_end(TIMEOUT - MS)).await;
        assert_eq!(
            events,
            vec![Ok(Event::new(
                TurnId(0),
                0,
                SttEvent::Final {
                    text: "hi".into(),
                    start_ms: 0,
                    end_ms: 10
                }
            ))]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_at_the_timeout_after_the_input_ends_is_a_timeout() {
    guarded(async {
        let events = stt_run(stt_peer_final_after_end(TIMEOUT)).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_over_the_timeout_after_the_input_ends_is_a_timeout() {
    guarded(async {
        let events = stt_run(stt_peer_final_after_end(TIMEOUT + MS)).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("timed out"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_silent_child_does_not_time_out_while_input_is_still_flowing() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            io.hello("stt", stt_caps()).await;
            io.reader.until("end").await;
        });
        let stt = AdapterStt::start(peer, options()).await.unwrap();
        let frames = stream::iter(0..3)
            .then(|_| async {
                sleep(TIMEOUT * 2).await;
                AudioFrame::new(vec![0.0; 160], 16000)
            })
            .boxed();
        let events: Vec<_> = stt.run(frames, CancelToken::new()).collect().await;
        assert!(events.is_empty(), "{events:?}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn every_stt_event_survives_the_wire() {
    guarded(async {
        let script = [
            SttEvent::SpeechStarted,
            SttEvent::Partial {
                text: "h\u{e9}llo \"w\"\n\u{1}".into(),
                stable_prefix_len: 2,
            },
            SttEvent::Revision { replaces_from: 1 },
            SttEvent::EndOfTurnHint { p: 0.75 },
            SttEvent::SpeechStopped,
            SttEvent::Final {
                text: "hello".into(),
                start_ms: 3,
                end_ms: u64::MAX,
            },
        ];
        let expected: Vec<_> = script
            .iter()
            .cloned()
            .zip(0..)
            .map(|(kind, seq)| Event::new(TurnId(u64::MAX), seq, kind))
            .collect();
        let lines: Vec<String> = {
            let mut encoder = Encoder::new();
            expected
                .iter()
                .map(|event| encoder.encode(event).unwrap().json)
                .collect()
        };
        let peer = Peer::new(move |_, mut io: PeerIo| {
            let lines = lines.clone();
            async move {
                if io.hello("stt", stt_caps()).await.is_none()
                    || io.reader.until("end").await.is_none()
                {
                    return;
                }
                for line in lines {
                    io.writer.line(&line).await;
                }
            }
        });
        let events = stt_run(peer).await;
        assert_eq!(events, expected.into_iter().map(Ok).collect::<Vec<_>>());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn large_tts_frames_arrive_bit_for_bit() {
    guarded(async {
        let samples: Vec<f32> = (0..480_000)
            .map(|i| f32::from_bits(0x3f00_0000 ^ i))
            .collect();
        let event = Event::new(
            TurnId(7),
            0,
            TtsOutput::Audio {
                frame: AudioFrame::new(samples.clone(), 48_000),
                covers_text_range: 0..5,
            },
        );
        let done = Event::new(TurnId(7), 1, TtsOutput::Done);
        let mut encoder = Encoder::new();
        let first = encoder.encode(&event).unwrap();
        let second = encoder.encode(&done).unwrap();
        let peer = Peer::new(move |_, mut io: PeerIo| {
            let (first, second, samples) =
                (first.json.clone(), second.json.clone(), samples.clone());
            async move {
                if io.hello("tts", tts_caps()).await.is_none()
                    || io.reader.until("flush").await.is_none()
                {
                    return;
                }
                io.writer.line(&first).await;
                io.writer.samples(&samples).await;
                io.writer.line(&second).await;
                io.reader.until("end").await;
            }
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let input = tts_input(vec![
            TtsInput::Text {
                delta: "hello".into(),
            },
            TtsInput::Flush,
        ]);
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        assert_eq!(events, vec![Ok(event), Ok(done)]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn large_stt_frames_reach_the_child_bit_for_bit() {
    guarded(async {
    let samples: Vec<f32> = (0..480_000).map(|i| i as f32 * 0.5 - 7.25).collect();
    let (seen_tx, seen_rx) = oneshot::channel();
    let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
    let peer = Peer::new(move |n, mut io: PeerIo| {
        let seen_tx = seen_tx.clone();
        async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            let received = io.reader.recv().await;
            if let Some(tx) = seen_tx.lock().unwrap().take() {
                let _ = tx.send(received);
            }
            io.reader.until("end").await;
        }
    });
    let stt = AdapterStt::start(peer, options()).await.unwrap();
    let frames = stream::iter(vec![AudioFrame::new(samples.clone(), 24_000)]).boxed();
    let events: Vec<_> = stt.run(frames, CancelToken::new()).collect().await;
    assert!(events.is_empty(), "{events:?}");
    let (message, received) = seen_rx.await.unwrap().unwrap();
    assert_eq!(
        message,
        json!({"v": 1, "type": "audio", "audio": {"id": 0, "sample_rate": 24000, "samples": 480000}})
    );
    assert_eq!(received.unwrap(), samples);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn tts_input_is_sent_as_text_flush_and_end() {
    guarded(async {
        let (seen_tx, seen_rx) = oneshot::channel();
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = Peer::new(move |n, mut io: PeerIo| {
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                let mut seen = Vec::new();
                while let Some((message, _)) = io.reader.recv().await {
                    let end = message["type"] == "end";
                    seen.push(message);
                    if end {
                        break;
                    }
                }
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send(seen);
                }
            }
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let input = tts_input(vec![
            TtsInput::Text {
                delta: "a\"b".into(),
            },
            TtsInput::Flush,
        ]);
        let events: Vec<_> = tts.run(input, CancelToken::new()).collect().await;
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(
            seen_rx.await.unwrap(),
            vec![
                json!({"v": 1, "type": "text", "turn_id": 7, "seq": 0, "delta": "a\"b"}),
                json!({"v": 1, "type": "flush", "turn_id": 7, "seq": 1}),
                json!({"v": 1, "type": "end"}),
            ]
        );
    })
    .await;
}

fn streaming_tts_peer(cancelled_at: oneshot::Sender<(Instant, serde_json::Value)>) -> Peer {
    let cancelled_at = Arc::new(Mutex::new(Some(cancelled_at)));
    Peer::new(move |n, io: PeerIo| {
        let cancelled_at = cancelled_at.clone();
        async move {
            let mut io = io;
            io.hello("tts", tts_caps()).await;
            if n == 0 {
                return;
            }
            let PeerIo {
                mut reader,
                mut writer,
            } = io;
            if reader.until("text").await.is_none() {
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
                        r#"{{"v":1,"stage":"tts","turn_id":7,"seq":{seq},"kind":{{"type":"audio","audio":{{"id":{seq},"sample_rate":16000,"samples":160}},"covers_text_range":[0,1]}}}}"#
                    ))
                    .await;
                writer.samples(&[0.1; 160]).await;
                seq += 1;
                sleep(Duration::from_millis(10)).await;
            }
        }
    })
}

#[tokio::test(start_paused = true)]
async fn a_cancel_token_ends_the_audio_and_sends_cancel_within_100_ms() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let tts = AdapterTts::start(streaming_tts_peer(tx), options())
            .await
            .unwrap();
        let input = stream::iter(vec![Event::new(
            TurnId(7),
            0,
            TtsInput::Text {
                delta: "long".into(),
            },
        )])
        .chain(stream::pending())
        .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        for _ in 0..3 {
            assert!(matches!(
                events.next().await,
                Some(Ok(Event {
                    kind: TtsOutput::Audio { .. },
                    ..
                }))
            ));
        }
        let cancelled = Instant::now();
        cancel.cancel();
        assert!(events.next().await.is_none());
        assert!(cancelled.elapsed() < Duration::from_millis(100));
        let (received, message) = rx.await.unwrap();
        assert!(received - cancelled < Duration::from_millis(100));
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_cancel_message_goes_out_even_if_the_stream_is_not_polled() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let tts = AdapterTts::start(streaming_tts_peer(tx), options())
            .await
            .unwrap();
        let input = stream::iter(vec![Event::new(
            TurnId(7),
            0,
            TtsInput::Text {
                delta: "long".into(),
            },
        )])
        .chain(stream::pending())
        .boxed();
        let cancel = CancelToken::new();
        let mut events = tts.run(input, cancel.clone());
        assert!(events.next().await.is_some());
        let cancelled = Instant::now();
        cancel.cancel();
        let (received, _) = rx.await.unwrap();
        assert!(received - cancelled < Duration::from_millis(100));
        assert!(events.next().await.is_none());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_cancel_input_ends_the_audio_and_is_forwarded() {
    guarded(async {
        let (tx, rx) = oneshot::channel();
        let tts = AdapterTts::start(streaming_tts_peer(tx), options())
            .await
            .unwrap();
        let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
        input_tx
            .unbounded_send(Event::new(
                TurnId(7),
                0,
                TtsInput::Text {
                    delta: "long".into(),
                },
            ))
            .unwrap();
        let mut events = tts.run(input_rx.boxed(), CancelToken::new());
        assert!(events.next().await.is_some());
        let cancelled = Instant::now();
        input_tx
            .unbounded_send(Event::new(
                TurnId(7),
                1,
                TtsInput::Cancel { turn_id: TurnId(7) },
            ))
            .unwrap();
        while let Some(event) = events.next().await {
            assert!(event.is_ok());
            assert!(cancelled.elapsed() < Duration::from_millis(100));
        }
        assert!(cancelled.elapsed() < Duration::from_millis(100));
        let (received, message) = rx.await.unwrap();
        assert!(received - cancelled < Duration::from_millis(100));
        assert_eq!(message, json!({"v": 1, "type": "cancel", "turn_id": 7}));
    })
    .await;
}

async fn stt_error_from(line: &'static str) -> String {
    let peer = Peer::new(move |n, mut io: PeerIo| async move {
        io.hello("stt", stt_caps()).await;
        if n == 0 {
            return;
        }
        io.writer.line(line).await;
        io.reader.until("end").await;
    });
    let stt = AdapterStt::start(peer, options()).await.unwrap();
    let events: Vec<_> = stt
        .run(stream::pending().boxed(), CancelToken::new())
        .collect()
        .await;
    assert_eq!(events.len(), 1, "{events:?}");
    backend_message(events.into_iter().next().unwrap())
}

#[tokio::test(start_paused = true)]
async fn malformed_json_ends_the_run_with_an_error() {
    guarded(async {
        let message = stt_error_from(r#"{"v":1,"stage":"#).await;
        assert!(message.contains("malformed"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_unknown_wire_version_ends_the_run_with_an_error() {
    guarded(async {
        let message = stt_error_from(
            r#"{"v":2,"stage":"stt","turn_id":0,"seq":0,"kind":{"type":"speech_started"}}"#,
        )
        .await;
        assert!(message.contains("version 2"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_message_without_a_version_ends_the_run_with_an_error() {
    guarded(async {
        let message = stt_error_from(
            r#"{"stage":"stt","turn_id":0,"seq":0,"kind":{"type":"speech_started"}}"#,
        )
        .await;
        assert!(message.contains("version"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_unknown_event_kind_ends_the_run_with_an_error() {
    guarded(async {
        let message =
            stt_error_from(r#"{"v":1,"stage":"stt","turn_id":0,"seq":0,"kind":{"type":"laugh"}}"#)
                .await;
        assert!(message.contains("laugh"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_event_for_another_stage_ends_the_run_with_an_error() {
    guarded(async {
        let message =
            stt_error_from(r#"{"v":1,"stage":"tts","turn_id":0,"seq":0,"kind":{"type":"done"}}"#)
                .await;
        assert!(message.contains("stage"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_error_from_the_child_is_reported() {
    guarded(async {
        let message = stt_error_from(r#"{"v":1,"type":"error","message":"model missing"}"#).await;
        assert!(message.contains("model missing"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_audio_frame_with_the_wrong_id_ends_the_run_with_an_error() {
    guarded(async {
    let peer = Peer::new(|n, mut io: PeerIo| async move {
        io.hello("tts", tts_caps()).await;
        if n == 0 {
            return;
        }
        io.writer
            .line(r#"{"v":1,"stage":"tts","turn_id":0,"seq":0,"kind":{"type":"audio","audio":{"id":1,"sample_rate":16000,"samples":1},"covers_text_range":[0,1]}}"#)
            .await;
        io.writer.samples(&[0.0]).await;
        io.reader.until("end").await;
    });
    let tts = AdapterTts::start(peer, options()).await.unwrap();
    let events: Vec<_> = tts
        .run(stream::pending().boxed(), CancelToken::new())
        .collect()
        .await;
    assert_eq!(events.len(), 1, "{events:?}");
    let message = backend_message(events.into_iter().next().unwrap());
    assert!(message.contains("audio id"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn output_closed_before_the_input_ends_is_an_error() {
    guarded(async {
        let peer = Peer::new(|n, mut io: PeerIo| async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            io.writer.close().await;
            io.reader.until("end").await;
        });
        let stt = AdapterStt::start(peer, options()).await.unwrap();
        let events: Vec<_> = stt
            .run(stream::pending().boxed(), CancelToken::new())
            .collect()
            .await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(events.into_iter().next().unwrap());
        assert!(message.contains("closed its output"), "{message}");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_hello_for_the_wrong_role_is_refused() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            io.reader.recv().await;
            io.writer
                .send(json!({"v": 1, "type": "hello", "role": "tts", "capabilities": {}}))
                .await;
        });
        let message = backend_message(AdapterStt::start(peer, options()).await.map(|_| ()));
        assert!(message.contains("role"), "{message}");
    })
    .await;
}

#[test]
fn options_default_and_setters() {
    let options = AdapterOptions::default();
    assert_eq!(options.reply_timeout, Duration::from_secs(5));
    assert_eq!(options.exit_grace, Duration::from_secs(1));
    let options = options
        .reply_timeout(Duration::from_millis(3))
        .exit_grace(Duration::from_millis(4));
    assert_eq!(options.reply_timeout, Duration::from_millis(3));
    assert_eq!(options.exit_grace, Duration::from_millis(4));
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_a_blocked_write_closes_the_input_without_waiting_for_the_write() {
    guarded(async {
        let (seen_tx, seen_rx) = oneshot::channel();
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = Peer::new(move |n, mut io: PeerIo| {
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("stt", stt_caps()).await;
                if n == 0 {
                    return;
                }
                sleep(Duration::from_millis(40)).await;
                let received = io.reader.recv().await.map(|(message, _)| message);
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send(received);
                }
            }
        });
        let stt = AdapterStt::start(peer, options()).await.unwrap();
        let frame = AudioFrame::new(vec![0.5; 480_000], 16000);
        let input = stream::iter(vec![frame]).chain(stream::pending()).boxed();
        let cancel = CancelToken::new();
        let events = stt.run(input, cancel.clone());
        let run = tokio::spawn(events.collect::<Vec<_>>());
        sleep(Duration::from_millis(20)).await;
        cancel.cancel();
        assert_eq!(
            seen_rx.await.unwrap(),
            None,
            "the frame must be cut off, not finished behind the cancel"
        );
        assert!(run.await.unwrap().is_empty());
    })
    .await;
}

/// The cap on the TTS text queued while a write to the child is in flight,
/// as documented in docs/api-m9a.md; counted in the bytes of the queued lines,
/// newline included.
const QUEUE_CAP: usize = 64 * 1024;
const MORE_THAN_THE_PIPE: usize = 1 << 18;

fn text_line_len(seq: u64, delta: &str) -> usize {
    json!({"v": 1, "type": "text", "turn_id": 7, "seq": seq, "delta": delta})
        .to_string()
        .len()
        + 1
}

fn text(seq: u64, delta: String) -> Event<TtsInput> {
    Event::new(TurnId(7), seq, TtsInput::Text { delta })
}

/// Text events from `first_seq` on whose lines add up to exactly `total`
/// bytes, each line about 1 KiB.
fn texts_totalling(first_seq: u64, total: usize) -> Vec<Event<TtsInput>> {
    let mut events = Vec::new();
    let mut left = total;
    let mut seq = first_seq;
    while left > 0 {
        let empty = text_line_len(seq, "");
        let line = if left >= 1024 + 2 * empty { 1024 } else { left };
        assert!(line >= empty, "no line of {line} bytes for seq {seq}");
        let delta = "a".repeat(line - empty);
        assert_eq!(text_line_len(seq, &delta), line);
        events.push(text(seq, delta));
        left -= line;
        seq += 1;
    }
    events
}

fn counted(
    events: Vec<Event<TtsInput>>,
    taken: Arc<std::sync::atomic::AtomicUsize>,
) -> futures::stream::BoxStream<'static, Event<TtsInput>> {
    stream::iter(events)
        .inspect(move |_| {
            taken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
        .chain(stream::pending())
        .boxed()
}

fn stalled_tts_peer() -> Peer {
    Peer::new(|_, mut io: PeerIo| async move {
        io.hello("tts", tts_caps()).await;
        std::future::pending::<()>().await;
    })
}

/// Blocks a write behind a child that stops reading, then offers text whose
/// queued lines add up to `queued` bytes, then two probe texts. Returns how
/// many probes the run took.
async fn probes_taken_after_queueing(queued: usize) -> usize {
    let tts = AdapterTts::start(stalled_tts_peer(), options())
        .await
        .unwrap();
    let fill = texts_totalling(1, queued);
    let first_probe = 1 + fill.len() as u64;
    let mut events = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
    let offered = 1 + fill.len();
    events.extend(fill);
    events.push(text(first_probe, "probe".into()));
    events.push(text(first_probe + 1, "probe".into()));
    let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let cancel = CancelToken::new();
    let run = tokio::spawn(
        tts.run(counted(events, taken.clone()), cancel.clone())
            .collect::<Vec<_>>(),
    );
    sleep(Duration::from_secs(1)).await;
    let taken = taken.load(std::sync::atomic::Ordering::SeqCst);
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
async fn text_held_back_at_the_cap_arrives_in_order_once_the_child_reads_again() {
    guarded(async {
        let (resume_tx, resume_rx) = oneshot::channel::<()>();
        let (seen_tx, seen_rx) = oneshot::channel();
        let resume_rx = Arc::new(Mutex::new(Some(resume_rx)));
        let seen_tx = Arc::new(Mutex::new(Some(seen_tx)));
        let peer = Peer::new(move |n, mut io: PeerIo| {
            let resume_rx = resume_rx.clone();
            let seen_tx = seen_tx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                let resume = resume_rx.lock().unwrap().take().unwrap();
                let _ = resume.await;
                let mut seen = Vec::new();
                while let Some((message, _)) = io.reader.recv().await {
                    let end = message["type"] == "end";
                    seen.push(message);
                    if end {
                        break;
                    }
                }
                if let Some(tx) = seen_tx.lock().unwrap().take() {
                    let _ = tx.send(seen);
                }
            }
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let mut events = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
        events.extend(texts_totalling(1, 4 * QUEUE_CAP));
        let expected: Vec<_> = events
            .iter()
            .map(|event| match &event.kind {
                TtsInput::Text { delta } => {
                    json!({"v": 1, "type": "text", "turn_id": 7, "seq": event.seq, "delta": delta})
                }
                other => panic!("unexpected input {other:?}"),
            })
            .chain([json!({"v": 1, "type": "end"})])
            .collect();
        let offered = events.len();
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let input = stream::iter(events)
            .inspect({
                let taken = taken.clone();
                move |_| {
                    taken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            })
            .boxed();
        let run = tokio::spawn(tts.run(input, CancelToken::new()).collect::<Vec<_>>());
        sleep(Duration::from_secs(1)).await;
        let held = taken.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            held < offered,
            "all {offered} items were taken while stalled"
        );
        resume_tx.send(()).unwrap();
        let seen = seen_rx.await.unwrap();
        assert_eq!(seen.len(), expected.len());
        assert!(
            seen == expected,
            "the child got the text out of order or changed"
        );
        assert!(run.await.unwrap().is_empty());
        assert_eq!(taken.load(std::sync::atomic::Ordering::SeqCst), offered);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_cancel_token_ends_a_run_with_a_full_queue_at_once() {
    guarded(async {
        let tts = AdapterTts::start(stalled_tts_peer(), options())
            .await
            .unwrap();
        let mut events = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
        events.extend(texts_totalling(1, 2 * QUEUE_CAP));
        let offered = events.len();
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cancel = CancelToken::new();
        let run = tokio::spawn(
            tts.run(counted(events, taken.clone()), cancel.clone())
                .collect::<Vec<_>>(),
        );
        sleep(Duration::from_secs(1)).await;
        assert!(taken.load(std::sync::atomic::Ordering::SeqCst) < offered);
        let cancelled = Instant::now();
        cancel.cancel();
        assert!(run.await.unwrap().is_empty());
        assert!(cancelled.elapsed() < Duration::from_millis(100));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_cancel_input_behind_a_full_queue_takes_effect_once_the_write_finishes() {
    guarded(async {
        let (resume_tx, resume_rx) = oneshot::channel::<()>();
        let resume_rx = Arc::new(Mutex::new(Some(resume_rx)));
        let peer = Peer::new(move |n, mut io: PeerIo| {
            let resume_rx = resume_rx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                let resume = resume_rx.lock().unwrap().take().unwrap();
                let _ = resume.await;
                while io.reader.recv().await.is_some() {}
            }
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let mut events = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
        events.extend(texts_totalling(1, QUEUE_CAP));
        let before_cancel = events.len();
        let cancel_seq = before_cancel as u64;
        events.push(Event::new(
            TurnId(7),
            cancel_seq,
            TtsInput::Cancel { turn_id: TurnId(7) },
        ));
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let run = tokio::spawn(
            tts.run(counted(events, taken.clone()), CancelToken::new())
                .collect::<Vec<_>>(),
        );
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            taken.load(std::sync::atomic::Ordering::SeqCst),
            before_cancel,
            "the cancel must wait behind the full queue"
        );
        assert!(
            !run.is_finished(),
            "the run ended before the write finished"
        );
        let resumed = Instant::now();
        resume_tx.send(()).unwrap();
        assert!(run.await.unwrap().is_empty());
        assert!(resumed.elapsed() < Duration::from_millis(100));
        assert_eq!(
            taken.load(std::sync::atomic::Ordering::SeqCst),
            before_cancel + 1
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn read_ahead_fills_the_queue_again_when_a_later_write_blocks() {
    guarded(async {
        let mut first_batch = vec![text(0, "x".repeat(MORE_THAN_THE_PIPE))];
        first_batch.extend(texts_totalling(1, QUEUE_CAP));
        let first_len = first_batch.len();
        let second_seq = first_len as u64;
        let second_fill = texts_totalling(second_seq + 1, QUEUE_CAP);
        let second_fill_len = second_fill.len();
        let probe_seq = second_seq + 1 + second_fill_len as u64;
        let mut events = first_batch;
        events.push(text(second_seq, "y".repeat(MORE_THAN_THE_PIPE)));
        events.extend(second_fill);
        events.push(text(probe_seq, "probe".into()));

        let (resume_tx, resume_rx) = oneshot::channel::<()>();
        let resume_rx = Arc::new(Mutex::new(Some(resume_rx)));
        let peer = Peer::new(move |n, mut io: PeerIo| {
            let resume_rx = resume_rx.clone();
            async move {
                io.hello("tts", tts_caps()).await;
                if n == 0 {
                    return;
                }
                let resume = resume_rx.lock().unwrap().take().unwrap();
                let _ = resume.await;
                for _ in 0..first_len {
                    io.reader.recv().await;
                }
                std::future::pending::<()>().await;
            }
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cancel = CancelToken::new();
        let run = tokio::spawn(
            tts.run(counted(events, taken.clone()), cancel.clone())
                .collect::<Vec<_>>(),
        );
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            taken.load(std::sync::atomic::Ordering::SeqCst),
            first_len,
            "the first stall must stop read-ahead at the cap"
        );
        resume_tx.send(()).unwrap();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            taken.load(std::sync::atomic::Ordering::SeqCst),
            first_len + 1 + second_fill_len,
            "read-ahead must resume after the first write and stop at the cap again"
        );
        assert!(!run.is_finished());
        cancel.cancel();
        assert!(run.await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_tts_consumer_that_pauses_with_a_flush_open_loses_nothing() {
    guarded(async {
        let peer = Peer::new(|_, mut io: PeerIo| async move {
            if io.hello("tts", tts_caps()).await.is_none()
                || io.reader.until("flush").await.is_none()
            {
                return;
            }
            for seq in 0..8 {
                io.writer
                    .send(
                        json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": seq, "kind": {
                            "type": "audio",
                            "audio": {"id": seq, "sample_rate": 16000, "samples": 1},
                            "covers_text_range": [0, 1]
                        }}),
                    )
                    .await;
                io.writer.samples(&[0.5]).await;
            }
            io.writer
                .send(json!({"v": 1, "stage": "tts", "turn_id": 7, "seq": 8,
                    "kind": {"type": "done"}}))
                .await;
            io.reader.until("end").await;
        });
        let tts = AdapterTts::start(peer, options()).await.unwrap();
        let input = tts_input(vec![TtsInput::Flush])
            .chain(stream::pending())
            .boxed();
        let mut events = tts.run(input, CancelToken::new());
        for expected in 0..=8 {
            let event = events.next().await.unwrap();
            assert_eq!(event.map(|event| event.seq), Ok(expected));
            if expected == 0 {
                tokio::time::sleep(TIMEOUT * 4).await;
            }
        }
    })
    .await;
}
