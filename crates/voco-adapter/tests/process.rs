#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{faulty, sample};
use futures::stream::BoxStream;
use futures::{StreamExt, stream};
use voco_adapter::{AdapterOptions, AdapterStt, AdapterTts, ChildCommand};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Stt, SttEvent, Tts, TtsInput,
    TtsOutput, TurnId,
};

const GUARD: Duration = Duration::from_secs(20);
const CANCEL_BOUND: Duration = Duration::from_millis(100);

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_secs(10))
        .exit_grace(Duration::from_millis(200))
}

async fn collect<T: Send + 'static>(events: EventStream<T>) -> Vec<Result<Event<T>, Error>> {
    tokio::time::timeout(GUARD, events.collect())
        .await
        .expect("the run must not hang")
}

fn backend_message<T: std::fmt::Debug>(result: &Result<T, Error>) -> String {
    match result {
        Err(Error::Backend(message)) => message.clone(),
        other => panic!("expected a backend error, got {other:?}"),
    }
}

fn tts_text(
    text: &str,
    then: BoxStream<'static, Event<TtsInput>>,
) -> BoxStream<'static, Event<TtsInput>> {
    stream::iter(vec![Event::new(
        TurnId(4),
        0,
        TtsInput::Text { delta: text.into() },
    )])
    .chain(then)
    .boxed()
}

struct PidFile(PathBuf);

impl PidFile {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("voco-adapter-{name}-{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn command(&self, role: &str, fault: &str) -> ChildCommand {
        faulty(role, fault).env("VOCO_TEST_PID_FILE", &self.0)
    }

    #[cfg(target_os = "linux")]
    async fn assert_reaped(&self, within: Duration) {
        let pid = std::fs::read_to_string(&self.0).expect("the child wrote its pid");
        let stat = PathBuf::from("/proc").join(pid.trim()).join("stat");
        let begun = Instant::now();
        while let Ok(text) = std::fs::read_to_string(&stat) {
            let state = text.rsplit(')').next().unwrap_or("").trim_start();
            assert!(
                begun.elapsed() < within,
                "child {pid} still present after {within:?}, state {state:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[cfg(not(target_os = "linux"))]
    async fn assert_reaped(&self, _within: Duration) {
        assert!(self.0.exists(), "the child wrote its pid");
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[tokio::test]
async fn the_sample_stt_runs_as_a_subprocess() {
    let stt = AdapterStt::start(sample("stt.py"), options())
        .await
        .unwrap();
    assert_eq!(
        stt.capabilities(),
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![16000])
    );
    let frames = vec![
        AudioFrame::new(vec![0.5; 1600], 16000),
        AudioFrame::new(vec![-0.25; 1600], 16000),
    ];
    let events = collect(stt.run(stream::iter(frames).boxed(), CancelToken::new())).await;
    let kinds: Vec<SttEvent> = events.into_iter().map(|e| e.unwrap().kind).collect();
    assert_eq!(
        kinds,
        vec![
            SttEvent::SpeechStarted,
            SttEvent::Partial {
                text: "frames=1".into(),
                stable_prefix_len: 0
            },
            SttEvent::Partial {
                text: "frames=2".into(),
                stable_prefix_len: 0
            },
            SttEvent::SpeechStopped,
            SttEvent::Final {
                text: "samples=3200 sum=400.000".into(),
                start_ms: 0,
                end_ms: 200
            },
        ]
    );
}

#[tokio::test]
async fn the_sample_stt_takes_large_frames() {
    let stt = AdapterStt::start(sample("stt.py"), options())
        .await
        .unwrap();
    let samples: Vec<f32> = (0..480_000).map(|i| (i % 4) as f32 * 0.25).collect();
    let frames = vec![AudioFrame::new(samples, 48_000)];
    let events = collect(stt.run(stream::iter(frames).boxed(), CancelToken::new())).await;
    let last = events.last().unwrap().as_ref().unwrap();
    assert_eq!(
        last.kind,
        SttEvent::Final {
            text: "samples=480000 sum=180000.000".into(),
            start_ms: 0,
            end_ms: 10_000
        }
    );
}

#[tokio::test]
async fn the_sample_tts_runs_as_a_subprocess() {
    let tts = AdapterTts::start(sample("tts.py"), options())
        .await
        .unwrap();
    assert_eq!(
        tts.capabilities(),
        Capabilities::default()
            .takes_text(true)
            .emits_audio(true)
            .sample_rates(vec![16000])
    );
    let input = tts_text(
        "h\u{e9}",
        stream::iter(vec![Event::new(TurnId(4), 1, TtsInput::Flush)]).boxed(),
    );
    let events = collect(tts.run(input, CancelToken::new())).await;
    let events: Vec<Event<TtsOutput>> = events.into_iter().map(Result::unwrap).collect();
    assert_eq!(events.len(), 3, "{events:?}");
    assert!(events.iter().all(|e| e.turn_id == TurnId(4)));
    assert_eq!(
        events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    let ranges: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            TtsOutput::Audio {
                frame,
                covers_text_range,
            } => {
                assert_eq!((frame.samples.len(), frame.sample_rate), (160, 16000));
                Some(covers_text_range.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(ranges, vec![0..1, 1..3]);
    assert_eq!(events[2].kind, TtsOutput::Done);
}

async fn audio_then_cancel(cancel_by_input: bool) {
    let tts = AdapterTts::start(sample("tts.py"), options())
        .await
        .unwrap();
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    let cancel = CancelToken::new();
    let mut events = tts.run(tts_text(&"x".repeat(500), input_rx.boxed()), cancel.clone());
    for _ in 0..3 {
        let event = tokio::time::timeout(GUARD, events.next()).await.unwrap();
        assert!(matches!(
            event,
            Some(Ok(Event {
                kind: TtsOutput::Audio { .. },
                ..
            }))
        ));
    }
    let cancelled = Instant::now();
    if cancel_by_input {
        input_tx
            .unbounded_send(Event::new(
                TurnId(4),
                1,
                TtsInput::Cancel { turn_id: TurnId(4) },
            ))
            .unwrap();
    } else {
        cancel.cancel();
    }
    let rest = collect(events).await;
    let silent = cancelled.elapsed();
    assert!(
        rest.iter().all(|e| matches!(
            e,
            Ok(Event {
                kind: TtsOutput::Audio { .. },
                ..
            })
        )),
        "{rest:?}"
    );
    assert!(
        silent < CANCEL_BOUND,
        "audio ran {silent:?} after the cancel"
    );
}

#[tokio::test]
async fn a_cancel_token_stops_the_sample_tts_within_100_ms() {
    audio_then_cancel(false).await;
}

#[tokio::test]
async fn a_cancel_input_stops_the_sample_tts_within_100_ms() {
    audio_then_cancel(true).await;
}

#[tokio::test]
async fn a_cancelled_child_is_reaped() {
    let pid = PidFile::new("cancelled");
    let tts = AdapterTts::start(pid.command("tts", "ignore_cancel"), options())
        .await
        .unwrap();
    let cancel = CancelToken::new();
    let mut events = tts.run(tts_text("x", stream::pending().boxed()), cancel.clone());
    let _ = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    cancel.cancel();
    let _ = collect(events).await;
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_child_killed_mid_turn_does_not_hang_the_turn() {
    for role in ["stt", "tts"] {
        let pid = PidFile::new(&format!("killed-{role}"));
        let command = pid.command(role, "die_mid_turn");
        let begun = Instant::now();
        let events = if role == "stt" {
            let stt = AdapterStt::start(command, options()).await.unwrap();
            let events = collect(stt.run(stream::pending().boxed(), CancelToken::new())).await;
            events
                .into_iter()
                .map(|e| e.map(|_| ()))
                .collect::<Vec<_>>()
        } else {
            let tts = AdapterTts::start(command, options()).await.unwrap();
            let events =
                collect(tts.run(tts_text("x", stream::pending().boxed()), CancelToken::new()))
                    .await;
            events
                .into_iter()
                .map(|e| e.map(|_| ()))
                .collect::<Vec<_>>()
        };
        assert!(begun.elapsed() < Duration::from_secs(10));
        assert_eq!(events.len(), 2, "{role}: {events:?}");
        assert!(events[0].is_ok(), "{role}: {events:?}");
        let message = backend_message(&events[1]);
        assert!(message.contains("closed its output"), "{role}: {message}");
        pid.assert_reaped(Duration::from_secs(5)).await;
    }
}

#[tokio::test]
async fn a_child_that_exits_at_start_fails_the_start() {
    let message = backend_message(
        &AdapterStt::start(faulty("stt", "exit_at_start"), options())
            .await
            .map(|_| ()),
    );
    assert!(message.contains("closed its output"), "{message}");
}

#[tokio::test]
async fn a_child_with_an_unknown_wire_version_fails_the_start() {
    let message = backend_message(
        &AdapterTts::start(faulty("tts", "bad_version"), options())
            .await
            .map(|_| ()),
    );
    assert!(message.contains("version 2"), "{message}");
}

#[tokio::test]
async fn a_child_that_writes_malformed_json_fails_the_run() {
    let stt = AdapterStt::start(faulty("stt", "malformed"), options())
        .await
        .unwrap();
    let events = collect(stt.run(stream::pending().boxed(), CancelToken::new())).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(backend_message(&events[0]).contains("malformed"));
}

#[tokio::test]
async fn a_child_that_never_answers_times_out() {
    let timeout = Duration::from_millis(300);
    let begun = Instant::now();
    let started =
        AdapterStt::start(faulty("stt", "silent"), options().reply_timeout(timeout)).await;
    let elapsed = begun.elapsed();
    assert!(backend_message(&started.map(|_| ())).contains("timed out"));
    assert!(elapsed >= timeout, "{elapsed:?}");
    assert!(elapsed < timeout + Duration::from_secs(5), "{elapsed:?}");
}

#[tokio::test]
async fn a_child_that_hangs_after_the_input_ends_times_out_and_is_killed() {
    let pid = PidFile::new("hang");
    let stt = AdapterStt::start(
        pid.command("stt", "hang_after_end"),
        options().reply_timeout(Duration::from_millis(300)),
    )
    .await
    .unwrap();
    let begun = Instant::now();
    let events = collect(stt.run(stream::empty().boxed(), CancelToken::new())).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(backend_message(&events[0]).contains("timed out"));
    assert!(begun.elapsed() < Duration::from_secs(5));
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn output_closed_while_input_is_open_ends_the_turn() {
    let pid = PidFile::new("closed");
    let tts = AdapterTts::start(pid.command("tts", "close_stdout"), options())
        .await
        .unwrap();
    let begun = Instant::now();
    let events =
        collect(tts.run(tts_text("x", stream::pending().boxed()), CancelToken::new())).await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(backend_message(&events[1]).contains("closed its output"));
    assert!(begun.elapsed() < Duration::from_secs(5));
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_clean_run_leaves_no_zombie() {
    let pid = PidFile::new("clean");
    let stt = AdapterStt::start(pid.command("stt", "clean"), options())
        .await
        .unwrap();
    let events = collect(stt.run(stream::empty().boxed(), CancelToken::new())).await;
    assert!(events.is_empty(), "{events:?}");
    pid.assert_reaped(Duration::ZERO).await;
}
