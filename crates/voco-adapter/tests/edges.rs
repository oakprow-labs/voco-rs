mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Peer, PeerIo, stt_caps, tts_caps};
use futures::future::{BoxFuture, ready};
use futures::{FutureExt, StreamExt, stream};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep};
use voco_adapter::{AdapterOptions, AdapterStt, AdapterTts, Channel, Launch};
use voco_core::{
    AudioFrame, CancelToken, Error, Event, MidOutput, Stt, SttEvent, Tts, TtsInput, TurnId,
};
use voco_wire::{Encoder, MAX_LINE_BYTES, WireError};

const TIMEOUT: Duration = Duration::from_millis(500);
const MS: Duration = Duration::from_millis(1);
const CANCEL_BOUND: Duration = Duration::from_millis(100);
const GUARD: Duration = Duration::from_secs(600);

async fn guarded<F: std::future::Future>(
    body: F,
) -> Result<F::Output, tokio::time::error::Elapsed> {
    tokio::time::timeout(GUARD, body).await
}

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(TIMEOUT)
        .exit_grace(Duration::from_millis(50))
}

fn backend_message<T: std::fmt::Debug>(result: &Result<T, Error>) -> String {
    match result {
        Err(Error::Backend(message)) => message.clone(),
        other => format!("expected a backend error, got {other:?}"),
    }
}

fn final_event(text: String) -> Event<SttEvent> {
    Event::new(
        TurnId(0),
        0,
        SttEvent::Final {
            text,
            start_ms: 0,
            end_ms: 10,
        },
    )
}

/// A text whose escaped form makes an STT final's wire line `len` bytes
/// long, made mostly of quotes, each of which JSON escaping doubles.
fn text_for_line_len(len: usize) -> String {
    let body = len - empty_final_line().len();
    let mut text = "\"".repeat(body / 2);
    text.push_str(&"a".repeat(body % 2));
    text
}

fn empty_final_line() -> String {
    Encoder::new()
        .encode(&final_event(String::new()))
        .map_or_else(|e| e.to_string(), |encoded| encoded.json)
}

/// The line the encoder would write for a final with `text`, built without
/// the encoder.
fn final_line(text: &str) -> String {
    let escaped = serde_json::to_string(text).unwrap_or_default();
    empty_final_line().replacen(r#""text":"""#, &format!(r#""text":{escaped}"#), 1)
}

async fn stt_reading(line: String) -> Result<Vec<Result<Event<SttEvent>, Error>>, Error> {
    let line = Arc::new(line);
    let peer = Peer::new(move |n, mut io: PeerIo| {
        let line = line.clone();
        async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            io.reader.until("end").await;
            io.writer.line(&line).await;
        }
    });
    let stt = AdapterStt::start(peer, options()).await?;
    Ok(stt
        .run(stream::empty().boxed(), CancelToken::new())
        .collect()
        .await)
}

#[tokio::test(start_paused = true)]
async fn an_encoded_line_one_byte_under_the_limit_reaches_the_parent() {
    guarded(async {
        let event = final_event(text_for_line_len(MAX_LINE_BYTES - 1));
        let line = Encoder::new().encode(&event).unwrap().json;
        assert_eq!(line.len(), MAX_LINE_BYTES - 1);
        assert_eq!(stt_reading(line).await.unwrap(), vec![Ok(event)]);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_encoded_line_exactly_at_the_limit_reaches_the_parent() {
    guarded(async {
        let event = final_event(text_for_line_len(MAX_LINE_BYTES));
        let line = Encoder::new().encode(&event).unwrap().json;
        assert_eq!(line.len(), MAX_LINE_BYTES);
        assert_eq!(stt_reading(line).await.unwrap(), vec![Ok(event)]);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_line_one_byte_over_the_limit_is_refused_by_both_sides() {
    guarded(async {
        let text = text_for_line_len(MAX_LINE_BYTES + 1);
        let result = Encoder::new().encode(&final_event(text.clone()));
        assert!(
            matches!(result, Err(WireError::LineTooLong { bytes, .. }) if bytes == MAX_LINE_BYTES + 1),
            "{result:?}"
        );
        let line = final_line(&text);
        assert_eq!(line.len(), MAX_LINE_BYTES + 1);
        let events = stt_reading(line).await.unwrap();
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(&events[0]);
        assert!(message.contains("longer than"), "{message}");
    })
    .await
    .unwrap();
}

#[test]
fn the_stress_case_of_600_000_quotes_is_refused_by_the_encoder() {
    let event = Event::new(
        TurnId(1),
        1,
        MidOutput::TextDelta {
            text: "\"".repeat(600_000),
        },
    );
    assert!(matches!(
        Encoder::new().encode(&event),
        Err(WireError::LineTooLong { .. })
    ));
}

/// Answers the hello of the first launch only; every later child reads its
/// hello and stays silent, reporting when its input closes.
fn silent_after_start(
    role: &'static str,
    launches: Arc<AtomicUsize>,
    closed: Arc<Mutex<Option<oneshot::Sender<Instant>>>>,
) -> Peer {
    Peer::new(move |n, mut io: PeerIo| {
        let closed = closed.clone();
        launches.fetch_add(1, Ordering::SeqCst);
        async move {
            let caps = if role == "stt" {
                stt_caps()
            } else {
                tts_caps()
            };
            if n == 0 {
                io.hello(role, caps).await;
                return;
            }
            io.reader.recv().await;
            while io.reader.recv().await.is_some() {}
            if let Some(tx) = closed.lock().ok().and_then(|mut slot| slot.take()) {
                let _ = tx.send(Instant::now());
            }
        }
    })
}

#[derive(Clone, Copy, Debug)]
enum Role {
    Stt,
    Tts,
}

async fn cancel_during_handshake(role: Role, cancel_after: Option<Duration>) -> Result<(), Error> {
    let launches = Arc::new(AtomicUsize::new(0));
    let (closed_tx, closed_rx) = oneshot::channel();
    let closed = Arc::new(Mutex::new(Some(closed_tx)));
    let options = options().reply_timeout(Duration::from_millis(1500));
    let cancel = CancelToken::new();
    let mut events = match role {
        Role::Stt => {
            let peer = silent_after_start("stt", launches.clone(), closed);
            let stt = AdapterStt::start(peer, options).await?;
            stt.run(stream::pending().boxed(), cancel.clone())
                .map(|e| e.map(|_| ()))
                .boxed()
        }
        Role::Tts => {
            let peer = silent_after_start("tts", launches.clone(), closed);
            let tts = AdapterTts::start(peer, options).await?;
            tts.run(stream::pending().boxed(), cancel.clone())
                .map(|e| e.map(|_| ()))
                .boxed()
        }
    };
    let begun = Instant::now();
    match cancel_after {
        None => cancel.cancel(),
        Some(delay) => {
            let cancel = cancel.clone();
            tokio::spawn(async move {
                sleep(delay).await;
                cancel.cancel();
            });
        }
    }
    let first = events.next().await;
    let cancelled = begun + cancel_after.unwrap_or_default();
    assert!(first.is_none(), "{role:?}: {first:?}");
    assert!(
        Instant::now() - cancelled < CANCEL_BOUND,
        "{role:?}: ended {:?} after the cancel",
        Instant::now() - cancelled
    );
    match cancel_after {
        None => assert_eq!(launches.load(Ordering::SeqCst), 1, "{role:?}"),
        Some(_) => {
            let closed = closed_rx.await;
            assert!(
                closed.is_ok_and(|closed| closed - cancelled < CANCEL_BOUND),
                "{role:?}"
            );
        }
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_stt_run_cancelled_before_its_first_poll_ends_with_none_and_launches_nothing() {
    guarded(cancel_during_handshake(Role::Stt, None))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_tts_run_cancelled_before_its_first_poll_ends_with_none_and_launches_nothing() {
    guarded(cancel_during_handshake(Role::Tts, None))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_stt_run_cancelled_during_its_handshake_ends_with_none_within_100_ms() {
    guarded(cancel_during_handshake(Role::Stt, Some(20 * MS)))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_tts_run_cancelled_during_its_handshake_ends_with_none_within_100_ms() {
    guarded(cancel_during_handshake(Role::Tts, Some(20 * MS)))
        .await
        .unwrap()
        .unwrap();
}

/// A peer on two separate pipes, so that it can close the one it reads
/// while keeping the one it writes open.
struct ClosesItsInput {
    launches: AtomicUsize,
    final_after: Option<Duration>,
}

impl Launch for ClosesItsInput {
    fn launch(&self) -> BoxFuture<'static, Result<Channel, Error>> {
        let n = self.launches.fetch_add(1, Ordering::SeqCst);
        let final_after = self.final_after;
        let (to_child, from_parent) = tokio::io::duplex(1 << 16);
        let (from_child, to_parent) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let mut input = BufReader::new(from_parent);
            let mut output = to_parent;
            let mut hello = String::new();
            let _ = input.read_line(&mut hello).await;
            let reply = json!({"v": 1, "type": "hello", "role": "stt", "capabilities": stt_caps()});
            let _ = output.write_all(format!("{reply}\n").as_bytes()).await;
            let _ = output.flush().await;
            if n == 0 {
                return;
            }
            drop(input);
            if let Some(delay) = final_after {
                sleep(delay).await;
                let line = Encoder::new()
                    .encode(&final_event("late".into()))
                    .map_or_else(|e| e.to_string(), |encoded| encoded.json);
                let _ = output.write_all(format!("{line}\n").as_bytes()).await;
                let _ = output.flush().await;
            }
            std::future::pending::<()>().await;
        });
        ready(Ok(Channel::new(from_child, to_child))).boxed()
    }
}

fn closes_its_input(final_after: Option<Duration>) -> ClosesItsInput {
    ClosesItsInput {
        launches: AtomicUsize::new(0),
        final_after,
    }
}

fn one_frame_then_open() -> futures::stream::BoxStream<'static, AudioFrame> {
    stream::iter(vec![AudioFrame::new(vec![0.0; 160], 16000)])
        .chain(stream::pending())
        .boxed()
}

#[tokio::test(start_paused = true)]
async fn a_failed_write_arms_the_reply_timeout() {
    guarded(async {
        let stt = AdapterStt::start(closes_its_input(None), options())
            .await
            .unwrap();
        let begun = Instant::now();
        let events: Vec<_> = stt
            .run(one_frame_then_open(), CancelToken::new())
            .collect()
            .await;
        assert_eq!(events.len(), 1, "{events:?}");
        let message = backend_message(&events[0]);
        assert!(message.contains("timed out"), "{message}");
        assert!(begun.elapsed() >= TIMEOUT, "{:?}", begun.elapsed());
        assert!(
            begun.elapsed() < TIMEOUT + CANCEL_BOUND,
            "{:?}",
            begun.elapsed()
        );
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn output_just_under_the_timeout_after_a_failed_write_is_still_delivered() {
    guarded(async {
        let stt = AdapterStt::start(closes_its_input(Some(TIMEOUT - MS)), options())
            .await
            .unwrap();
        let mut events = stt.run(one_frame_then_open(), CancelToken::new());
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            final_event("late".into())
        );
        let message = backend_message(&events.next().await.unwrap());
        assert!(message.contains("timed out"), "{message}");
        assert!(events.next().await.is_none());
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_cancel_after_a_failed_write_still_ends_the_run_with_none() {
    guarded(async {
        let stt = AdapterStt::start(closes_its_input(None), options())
            .await
            .unwrap();
        let cancel = CancelToken::new();
        let mut events = stt.run(one_frame_then_open(), cancel.clone());
        let canceller = cancel.clone();
        tokio::spawn(async move {
            sleep(TIMEOUT / 2).await;
            canceller.cancel();
        });
        assert!(events.next().await.is_none());
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_longest_reply_timeout_means_no_deadline() {
    guarded(async {
        let peer = Peer::new(|n, mut io: PeerIo| async move {
            io.hello("stt", stt_caps()).await;
            if n == 0 {
                return;
            }
            io.reader.until("end").await;
            sleep(Duration::from_secs(60)).await;
            let line = Encoder::new()
                .encode(&final_event("hi".into()))
                .unwrap()
                .json;
            io.writer.line(&line).await;
        });
        let stt = AdapterStt::start(peer, options().reply_timeout(Duration::MAX))
            .await
            .unwrap();
        let events: Vec<_> = stt
            .run(stream::empty().boxed(), CancelToken::new())
            .collect()
            .await;
        assert_eq!(events, vec![Ok(final_event("hi".into()))]);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_longest_reply_timeout_holds_a_tts_flush_open() {
    guarded(async {
        let peer = Peer::new(|n, mut io: PeerIo| async move {
            io.hello("tts", tts_caps()).await;
            if n == 0 {
                return;
            }
            io.reader.until("flush").await;
            sleep(Duration::from_secs(60)).await;
            io.writer
                .line(r#"{"v":1,"stage":"tts","turn_id":7,"seq":0,"kind":{"type":"done"}}"#)
                .await;
            io.reader.until("end").await;
        });
        let tts = AdapterTts::start(peer, options().reply_timeout(Duration::MAX))
            .await
            .unwrap();
        let input = stream::iter(vec![Event::new(TurnId(7), 0, TtsInput::Flush)])
            .chain(stream::pending())
            .boxed();
        let mut events = tts.run(input, CancelToken::new());
        let done = events.next().await.unwrap().unwrap();
        assert_eq!(done.seq, 0);
    })
    .await
    .unwrap();
}
