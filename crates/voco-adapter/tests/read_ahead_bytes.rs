//! The byte cap on messages read from the child and not yet taken.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use common::{Peer, PeerIo, PeerWriter, mid_caps, stt_caps, tts_caps};
use futures::stream::BoxStream;
use futures::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};
use voco_adapter::{AdapterMid, AdapterOptions, AdapterStt, AdapterTts};
use voco_core::{CancelToken, Mid, MidOutput, Stt, SttEvent, Tts, TtsOutput};

/// `READ_AHEAD_BYTES` in `run.rs`. Reading goes on while the bytes held are
/// under it (`<`), so the message that reaches it is the last one read.
const CAP: usize = 1 << 20;
const CAP_SAMPLES: usize = CAP / 4;
/// Too big for the pipe and the reader's own buffer together, so its write
/// finishes only if the adapter reads it.
const PROBE: usize = 256 * 1024;
const CANCEL_BOUND: Duration = Duration::from_millis(100);
const GUARD: Duration = Duration::from_secs(600);

async fn guarded<F: std::future::Future>(body: F) -> F::Output {
    timeout(GUARD, body).await.expect("the test must not hang")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Load {
    Text(usize),
    Audio(usize),
}

use Load::{Audio, Text};

fn caps(role: &str) -> Value {
    match role {
        "stt" => stt_caps(),
        "tts" => tts_caps(),
        _ => mid_caps(),
    }
}

async fn send(writer: &mut PeerWriter, role: &str, seq: usize, audio_id: &mut u64, load: Load) {
    let kind = match (role, load) {
        ("stt", Text(len)) => {
            json!({"type": "final", "text": "a".repeat(len), "start_ms": 0, "end_ms": 1})
        }
        (_, Text(len)) => json!({"type": "text_delta", "text": "a".repeat(len)}),
        (_, Audio(samples)) => {
            let audio = json!({"id": *audio_id, "sample_rate": 16000, "samples": samples});
            *audio_id += 1;
            json!({"type": "audio", "audio": audio, "covers_text_range": [0, 1]})
        }
    };
    writer
        .send(json!({"v": 1, "stage": role, "turn_id": 7, "seq": seq, "kind": kind}))
        .await;
    if let Audio(samples) = load {
        writer.samples(&vec![seq as f32; samples]).await;
    }
}

struct Run {
    events: BoxStream<'static, (u64, Load)>,
    cancel: CancelToken,
    /// Messages the peer has finished writing.
    written: Arc<AtomicUsize>,
    saw_cancel: Arc<AtomicBool>,
    peer_done: Arc<AtomicBool>,
}

/// Starts a run against a peer that writes `loads` as fast as it can.
async fn start(role: &'static str, loads: Vec<Load>) -> Run {
    let written = Arc::new(AtomicUsize::new(0));
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let peer_done = Arc::new(AtomicBool::new(false));
    let peer = {
        let (written, saw_cancel, peer_done) =
            (written.clone(), saw_cancel.clone(), peer_done.clone());
        Peer::new(move |n, mut io: PeerIo| {
            let loads = loads.clone();
            let (written, saw_cancel, peer_done) =
                (written.clone(), saw_cancel.clone(), peer_done.clone());
            async move {
                io.hello(role, caps(role)).await;
                if n == 0 {
                    return;
                }
                let PeerIo {
                    mut reader,
                    mut writer,
                } = io;
                let write = async {
                    let mut audio_id = 0;
                    for (seq, load) in loads.into_iter().enumerate() {
                        send(&mut writer, role, seq, &mut audio_id, load).await;
                        written.fetch_add(1, SeqCst);
                    }
                };
                let read = async {
                    if reader.until("cancel").await.is_some() {
                        saw_cancel.store(true, SeqCst);
                    }
                };
                futures::join!(write, read);
                peer_done.store(true, SeqCst);
            }
        })
    };
    let options = AdapterOptions::default().exit_grace(Duration::from_millis(50));
    let cancel = CancelToken::new();
    let events = match role {
        "stt" => AdapterStt::start(peer, options)
            .await
            .unwrap()
            .run(stream::pending().boxed(), cancel.clone())
            .map(|event| {
                let event = event.unwrap();
                match event.kind {
                    SttEvent::Final { text, .. } => (event.seq, Text(text.len())),
                    other => panic!("{other:?}"),
                }
            })
            .boxed(),
        "tts" => AdapterTts::start(peer, options)
            .await
            .unwrap()
            .run(stream::pending().boxed(), cancel.clone())
            .map(|event| {
                let event = event.unwrap();
                match event.kind {
                    TtsOutput::Audio { frame, .. } => {
                        assert!(frame.samples.iter().all(|s| *s == event.seq as f32));
                        (event.seq, Audio(frame.samples.len()))
                    }
                    other => panic!("{other:?}"),
                }
            })
            .boxed(),
        _ => AdapterMid::start(peer, options)
            .await
            .unwrap()
            .run(stream::pending().boxed(), cancel.clone())
            .map(|event| {
                let event = event.unwrap();
                match event.kind {
                    MidOutput::TextDelta { text } => (event.seq, Text(text.len())),
                    MidOutput::AudioFrame { frame } => {
                        assert!(frame.samples.iter().all(|s| *s == event.seq as f32));
                        (event.seq, Audio(frame.samples.len()))
                    }
                    other => panic!("{other:?}"),
                }
            })
            .boxed(),
    };
    Run {
        events,
        cancel,
        written,
        saw_cancel,
        peer_done,
    }
}

fn first(role: &str) -> Load {
    if role == "tts" { Audio(1) } else { Text(1) }
}

fn probe(role: &str) -> Load {
    if role == "tts" {
        Audio(PROBE / 4)
    } else {
        Text(PROBE)
    }
}

/// Takes a first message, lets the child write `fill` and then a probe while
/// the stream is not polled, and says whether the probe was read. Then checks
/// that every message arrives, in order.
async fn probe_is_read_behind(role: &'static str, fill: &[Load]) -> bool {
    let mut loads = vec![first(role)];
    loads.extend(fill);
    loads.push(probe(role));
    let mut run = start(role, loads.clone()).await;
    assert_eq!(run.events.next().await, Some((0, loads[0])));
    sleep(Duration::from_secs(1)).await;
    let written = run.written.load(SeqCst);
    assert!(
        written > fill.len(),
        "only {written} messages were read, before the cap"
    );
    for (seq, load) in loads.iter().enumerate().skip(1) {
        assert_eq!(run.events.next().await, Some((seq as u64, *load)));
    }
    written == loads.len()
}

#[tokio::test(start_paused = true)]
async fn text_one_byte_under_the_cap_lets_the_next_message_in() {
    guarded(async {
        for role in ["stt", "mid"] {
            let fill = [Text(CAP / 2), Text(CAP / 2 - 1)];
            assert!(probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn text_exactly_at_the_cap_blocks_the_child() {
    guarded(async {
        for role in ["stt", "mid"] {
            let fill = [Text(CAP / 2), Text(CAP / 2)];
            assert!(!probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn text_one_byte_over_the_cap_blocks_the_child() {
    guarded(async {
        for role in ["stt", "mid"] {
            let fill = [Text(CAP / 2), Text(CAP / 2 + 1)];
            assert!(!probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn audio_one_sample_under_the_cap_lets_the_next_message_in() {
    guarded(async {
        for role in ["tts", "mid"] {
            let fill = [Audio(CAP_SAMPLES - 1)];
            assert!(probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn audio_exactly_at_the_cap_blocks_the_child() {
    guarded(async {
        for role in ["tts", "mid"] {
            let fill = [Audio(CAP_SAMPLES)];
            assert!(!probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn audio_one_sample_over_the_cap_blocks_the_child() {
    guarded(async {
        for role in ["tts", "mid"] {
            let fill = [Audio(CAP_SAMPLES + 1)];
            assert!(!probe_is_read_behind(role, &fill).await, "{role}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn messages_larger_than_the_cap_are_read_one_at_a_time_and_all_arrive() {
    guarded(async {
        let frame = Audio(3 * CAP_SAMPLES);
        let mut run = start("tts", vec![frame; 5]).await;
        for seq in 0..5 {
            assert_eq!(run.events.next().await, Some((seq as u64, frame)));
            sleep(Duration::from_secs(1)).await;
            assert_eq!(run.written.load(SeqCst), (seq + 2).min(5));
        }
    })
    .await;
}

/// A run whose reader waits at the cap with two messages still to come.
async fn run_at_the_cap() -> Run {
    let fill = Audio(CAP_SAMPLES);
    let mut run = start("tts", vec![Audio(1), fill, fill, fill]).await;
    assert_eq!(run.events.next().await, Some((0, Audio(1))));
    sleep(Duration::from_secs(1)).await;
    assert_eq!(run.written.load(SeqCst), 2);
    run
}

#[tokio::test(start_paused = true)]
async fn a_cancel_ends_a_run_that_waits_at_the_cap() {
    guarded(async {
        let mut run = run_at_the_cap().await;
        let cancelled = Instant::now();
        run.cancel.cancel();
        assert_eq!(run.events.next().await, None);
        assert!(cancelled.elapsed() < CANCEL_BOUND);
        sleep(CANCEL_BOUND).await;
        assert!(run.saw_cancel.load(SeqCst), "the peer saw no cancel");
        assert!(run.peer_done.load(SeqCst), "the peer is still blocked");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn dropping_the_stream_releases_a_child_blocked_at_the_cap() {
    guarded(async {
        let run = run_at_the_cap().await;
        drop(run.events);
        sleep(CANCEL_BOUND).await;
        assert!(run.peer_done.load(SeqCst), "the peer is still blocked");
    })
    .await;
}
