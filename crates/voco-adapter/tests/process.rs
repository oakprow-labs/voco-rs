#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{faulty, python, sample, sample_path};
use futures::stream::BoxStream;
use futures::{StreamExt, stream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use voco_adapter::{AdapterMid, AdapterOptions, AdapterStt, AdapterTts, ChildCommand};
use voco_core::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, Stt, SttEvent, TextKind, Tts, TtsInput, TtsOutput, TurnId, Usage,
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

    async fn assert_reaped(&self, within: Duration) {
        let pid = std::fs::read_to_string(&self.0).expect("the child wrote its pid");
        let pid = pid.trim();
        let begun = Instant::now();
        while present(pid) {
            assert!(
                begun.elapsed() < within,
                "child {pid} still present after {within:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[cfg(target_os = "linux")]
fn present(pid: &str) -> bool {
    PathBuf::from("/proc").join(pid).exists()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn present(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(windows)]
fn present(pid: &str) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&out.stdout);
    !text.trim().is_empty() && !text.contains("INFO:")
}

struct Trace(PathBuf);

impl Trace {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("voco-adapter-{name}-{}.trace", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn clear(&self) {
        let _ = std::fs::remove_file(&self.0);
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    async fn wait_for(&self, line: &str, within: Duration) -> Vec<String> {
        let begun = Instant::now();
        loop {
            let lines = self.lines();
            if lines.iter().any(|l| l == line) || begun.elapsed() >= within {
                return lines;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn wait_for_prefix(&self, prefix: &str, within: Duration) -> Vec<String> {
        let begun = Instant::now();
        loop {
            let lines = self.lines();
            if lines.iter().any(|l| l.starts_with(prefix)) || begun.elapsed() >= within {
                return lines;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.clear();
    }
}

fn unix_seconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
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
    let trace = Trace::new(if cancel_by_input {
        "by-input"
    } else {
        "by-token"
    });
    let tts = AdapterTts::start(
        sample("tts.py").env("VOCO_SAMPLE_TRACE", &trace.0),
        options(),
    )
    .await
    .unwrap();
    trace.clear();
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
    let cancelled_at = unix_seconds(SystemTime::now());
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
    let lines = trace.wait_for("exit", Duration::from_secs(2)).await;
    let seen: f64 = lines
        .iter()
        .find_map(|l| l.strip_prefix("cancel "))
        .unwrap_or_else(|| panic!("the child never saw a cancel: {lines:?}"))
        .parse()
        .unwrap();
    assert!(
        seen - cancelled_at < CANCEL_BOUND.as_secs_f64(),
        "the child stopped {:.3} s after the cancel",
        seen - cancelled_at
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("exit"),
        "the child must exit by itself, not be killed: {lines:?}"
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

async fn sample_exit_status(name: &str, lines: &[&str]) -> std::process::ExitStatus {
    let mut child = tokio::process::Command::new(python())
        .arg("-B")
        .arg(sample_path(name))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    for line in lines {
        stdin.write_all(line.as_bytes()).await.unwrap();
        stdin.write_all(b"\n").await.unwrap();
    }
    stdin.flush().await.unwrap();
    let mut output = Vec::new();
    tokio::time::timeout(GUARD, stdout.read_to_end(&mut output))
        .await
        .expect("the sample must exit")
        .unwrap();
    let status = tokio::time::timeout(GUARD, child.wait())
        .await
        .unwrap()
        .unwrap();
    drop(stdin);
    status
}

const TTS_HELLO: &str = r#"{"v":1,"type":"hello","role":"tts"}"#;
const TTS_TEXT: &str = r#"{"v":1,"type":"text","turn_id":4,"seq":0,"delta":"xxxxx"}"#;
const STT_HELLO: &str = r#"{"v":1,"type":"hello","role":"stt"}"#;
const END: &str = r#"{"v":1,"type":"end"}"#;
const CANCEL: &str = r#"{"v":1,"type":"cancel","turn_id":4}"#;

#[tokio::test]
async fn the_samples_exit_with_status_0_after_end_and_after_cancel_with_stdin_open() {
    let flush = r#"{"v":1,"type":"flush","turn_id":4,"seq":1}"#;
    for (name, lines) in [
        ("tts.py", vec![TTS_HELLO, TTS_TEXT, flush, END]),
        ("tts.py", vec![TTS_HELLO, TTS_TEXT, CANCEL]),
        ("stt.py", vec![STT_HELLO, END]),
        ("stt.py", vec![STT_HELLO, r#"{"v":1,"type":"cancel"}"#]),
    ] {
        let status = sample_exit_status(name, &lines).await;
        assert!(status.success(), "{name} {lines:?}: {status:?}");
    }
}

#[tokio::test]
async fn a_cancel_during_a_blocked_write_kills_the_child_at_once() {
    let pid = PidFile::new("blocked");
    let stt = AdapterStt::start(
        pid.command("stt", "stop_reading"),
        options().exit_grace(Duration::from_secs(2)),
    )
    .await
    .unwrap();
    let frame = AudioFrame::new(vec![0.5; 4_000_000], 16000);
    let input = stream::iter(vec![frame]).chain(stream::pending()).boxed();
    let cancel = CancelToken::new();
    let mut events = stt.run(input, cancel.clone());
    let first = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    assert!(matches!(first, Some(Ok(_))), "{first:?}");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cancelled = Instant::now();
    cancel.cancel();
    let rest = collect(events).await;
    assert!(rest.is_empty(), "{rest:?}");
    assert!(cancelled.elapsed() < CANCEL_BOUND);
    pid.assert_reaped(Duration::from_secs(1)).await;
}

const MORE_THAN_A_PIPE: usize = 1 << 20;

async fn blocked_tts_then_cancel(by_input: bool) {
    let pid = PidFile::new(if by_input {
        "blocked-tts-input"
    } else {
        "blocked-tts-token"
    });
    let tts = AdapterTts::start(
        pid.command("tts", "stop_reading"),
        options().exit_grace(Duration::from_secs(2)),
    )
    .await
    .unwrap();
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    let cancel = CancelToken::new();
    let input = tts_text(&"x".repeat(MORE_THAN_A_PIPE), input_rx.boxed());
    let mut events = tts.run(input, cancel.clone());
    let first = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    assert!(matches!(first, Some(Ok(_))), "{first:?}");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cancelled = Instant::now();
    if by_input {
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
    assert!(rest.is_empty(), "{rest:?}");
    let ended = cancelled.elapsed();
    assert!(
        ended < CANCEL_BOUND,
        "the run ended {ended:?} after the cancel"
    );
    pid.assert_reaped(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn a_cancel_input_during_a_blocked_write_ends_the_run_and_kills_the_child() {
    blocked_tts_then_cancel(true).await;
}

#[tokio::test]
async fn a_cancel_token_during_a_blocked_tts_write_ends_the_run_and_kills_the_child() {
    blocked_tts_then_cancel(false).await;
}

#[tokio::test]
async fn a_slow_reader_gets_all_queued_text_in_order() {
    const DELTAS: u64 = 256;
    const DELTA: usize = 1024;
    let pid = PidFile::new("slow-reader");
    let tts = AdapterTts::start(pid.command("tts", "slow_reader"), options())
        .await
        .unwrap();
    let input = (0..DELTAS)
        .map(|seq| {
            let digit = char::from(b'0' + (seq % 10) as u8);
            Event::new(
                TurnId(4),
                seq,
                TtsInput::Text {
                    delta: digit.to_string().repeat(DELTA),
                },
            )
        })
        .chain([Event::new(TurnId(4), DELTAS, TtsInput::Flush)])
        .collect::<Vec<_>>();
    let events = collect(tts.run(stream::iter(input).boxed(), CancelToken::new())).await;
    let events: Vec<Event<TtsOutput>> = events.into_iter().map(Result::unwrap).collect();
    assert_eq!(events.len(), 2, "{events:?}");
    match &events[0].kind {
        TtsOutput::Audio {
            covers_text_range, ..
        } => assert_eq!(*covers_text_range, 0..DELTAS as usize * DELTA),
        other => panic!("expected audio, got {other:?}"),
    }
    assert_eq!(events[1].kind, TtsOutput::Done);
    pid.assert_reaped(Duration::from_secs(1)).await;
}

const FLOOD_FRAMES: u64 = 1000;
const FLOOD_SAMPLES: usize = 2400;
const FLOOD_HELD_AT_MOST: usize = 64;
const STALL: Duration = Duration::from_millis(300);

fn flood_samples(index: u64) -> Vec<f32> {
    (0..FLOOD_SAMPLES as u64)
        .map(|i| ((index * 31 + i) % 1024) as f32 / 1024.0 - 0.5)
        .collect()
}

fn frames_sent(trace: &Trace) -> usize {
    trace
        .lines()
        .iter()
        .filter(|l| l.starts_with("sent "))
        .count()
}

async fn wait_for_the_flood_to_stall(trace: &Trace) -> usize {
    let begun = Instant::now();
    let mut sent = frames_sent(trace);
    let mut since = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let now = frames_sent(trace);
        if now != sent {
            sent = now;
            since = Instant::now();
        } else if since.elapsed() >= STALL {
            return sent;
        }
        assert!(begun.elapsed() < GUARD, "the flood never stalled");
    }
}

fn assert_flood_frame(event: Option<Result<Event<TtsOutput>, Error>>, index: u64) {
    let event = event
        .unwrap_or_else(|| panic!("the run ended before frame {index}"))
        .unwrap();
    assert_eq!((event.turn_id, event.seq), (TurnId(4), index));
    let TtsOutput::Audio { frame, .. } = event.kind else {
        panic!("frame {index}: expected audio, got {:?}", event.kind);
    };
    assert_eq!(frame.sample_rate, 48_000);
    let got: Vec<u32> = frame.samples.iter().map(|s| s.to_bits()).collect();
    let want: Vec<u32> = flood_samples(index).iter().map(|s| s.to_bits()).collect();
    assert!(got == want, "frame {index} differs");
}

async fn start_flood(name: &str) -> (AdapterTts, Trace, PidFile) {
    let trace = Trace::new(name);
    let pid = PidFile::new(name);
    let tts = AdapterTts::start(
        pid.command("tts", "flood").env("VOCO_TEST_TRACE", &trace.0),
        options(),
    )
    .await
    .unwrap();
    trace.clear();
    (tts, trace, pid)
}

#[tokio::test]
async fn a_flooding_child_blocks_while_the_stream_is_not_polled_and_then_delivers_every_frame() {
    let (tts, trace, _pid) = start_flood("flood-resume").await;
    let mut events = tts.run(tts_text("x", stream::pending().boxed()), CancelToken::new());
    assert_flood_frame(tokio::time::timeout(GUARD, events.next()).await.unwrap(), 0);
    let sent = wait_for_the_flood_to_stall(&trace).await;
    assert!(
        sent <= FLOOD_HELD_AT_MOST,
        "the child wrote {sent} of {FLOOD_FRAMES} frames while the stream was not polled"
    );
    for index in 1..FLOOD_FRAMES {
        assert_flood_frame(
            tokio::time::timeout(GUARD, events.next()).await.unwrap(),
            index,
        );
    }
    let done = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    assert!(
        matches!(
            done,
            Some(Ok(Event {
                kind: TtsOutput::Done,
                ..
            }))
        ),
        "{done:?}"
    );
    assert_eq!(frames_sent(&trace), FLOOD_FRAMES as usize);
}

async fn flood_then_cancel(by_input: bool) {
    let (tts, trace, pid) = start_flood(if by_input {
        "flood-cancel-input"
    } else {
        "flood-cancel-token"
    })
    .await;
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    let cancel = CancelToken::new();
    let mut events = tts.run(tts_text("x", input_rx.boxed()), cancel.clone());
    assert_flood_frame(tokio::time::timeout(GUARD, events.next()).await.unwrap(), 0);
    let sent = wait_for_the_flood_to_stall(&trace).await;
    assert!(sent <= FLOOD_HELD_AT_MOST, "the child wrote {sent} frames");
    let cancelled_at = unix_seconds(SystemTime::now());
    if by_input {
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
    let lines = trace
        .wait_for_prefix("cancel ", Duration::from_secs(2))
        .await;
    let seen: f64 = lines
        .iter()
        .find_map(|l| l.strip_prefix("cancel "))
        .unwrap_or_else(|| panic!("the child never saw a cancel: {lines:?}"))
        .parse()
        .unwrap();
    assert!(
        seen - cancelled_at < CANCEL_BOUND.as_secs_f64(),
        "the child saw the cancel {:.3} s after it",
        seen - cancelled_at
    );
    let polled = Instant::now();
    let rest = collect(events).await;
    let ended = polled.elapsed();
    assert!(rest.is_empty(), "{} events after the cancel", rest.len());
    assert!(
        ended < CANCEL_BOUND,
        "the run ended {ended:?} after the poll"
    );
    pid.assert_reaped(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn a_cancel_token_ends_a_run_whose_channel_is_full_within_100_ms() {
    flood_then_cancel(false).await;
}

#[tokio::test]
async fn a_cancel_input_ends_a_run_whose_channel_is_full_within_100_ms() {
    flood_then_cancel(true).await;
}

async fn closed_input_run(pid: &PidFile) -> Vec<Result<Event<TtsOutput>, Error>> {
    let tts = AdapterTts::start(pid.command("tts", "close_stdin"), options())
        .await
        .unwrap();
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    let mut events = tts.run(tts_text("x", input_rx.boxed()), CancelToken::new());
    let first = events.next().await.unwrap();
    input_tx
        .unbounded_send(Event::new(
            TurnId(4),
            1,
            TtsInput::Text { delta: "y".into() },
        ))
        .unwrap();
    let mut all = vec![first];
    all.extend(events.collect::<Vec<_>>().await);
    pid.assert_reaped(Duration::from_secs(5)).await;
    all
}

#[test]
fn a_child_that_closes_its_input_early_still_delivers_its_output() {
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let pid = PidFile::new("closed-input");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _ = done_tx.send(runtime.block_on(closed_input_run(&pid)));
    });
    let events = done_rx
        .recv_timeout(GUARD)
        .expect("the run must end and the child be reaped");
    let kinds: Vec<_> = events
        .iter()
        .map(|e| {
            e.as_ref()
                .map(|e| (e.seq, matches!(e.kind, TtsOutput::Done)))
        })
        .collect();
    assert_eq!(events.len(), 4, "{events:?}");
    assert!(
        matches!(kinds[..3], [Ok((0, false)), Ok((1, false)), Ok((2, true))]),
        "{events:?}"
    );
    assert!(backend_message(&events[3]).contains("closed its output"));
}

const QUEUE_CAP: usize = 64 * 1024;

#[tokio::test]
async fn a_child_that_stops_reading_holds_a_fast_producer_at_the_queue_cap() {
    const DELTA: usize = 1024;
    const OFFERED: u64 = 1024;
    let pid = PidFile::new("held-at-cap");
    let tts = AdapterTts::start(
        pid.command("tts", "stop_reading"),
        options().exit_grace(Duration::from_secs(2)),
    )
    .await
    .unwrap();
    let taken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rest = stream::iter(1..OFFERED)
        .map(|seq| {
            Event::new(
                TurnId(4),
                seq,
                TtsInput::Text {
                    delta: "y".repeat(DELTA),
                },
            )
        })
        .inspect({
            let taken = taken.clone();
            move |_| {
                taken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
        .chain(stream::pending())
        .boxed();
    let cancel = CancelToken::new();
    let mut events = tts.run(
        tts_text(&"x".repeat(MORE_THAN_A_PIPE), rest),
        cancel.clone(),
    );
    let first = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    assert!(matches!(first, Some(Ok(_))), "{first:?}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let held = taken.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        held <= QUEUE_CAP.div_ceil(DELTA),
        "{held} texts of {DELTA} bytes were taken while the child read nothing"
    );
    assert!(held > 0, "nothing was read ahead");
    let cancelled = Instant::now();
    cancel.cancel();
    let rest = collect(events).await;
    assert!(rest.is_empty(), "{rest:?}");
    assert!(cancelled.elapsed() < CANCEL_BOUND);
    pid.assert_reaped(Duration::from_secs(1)).await;
}

/// The first launch answers the start's handshake; every later one is a
/// child that never answers.
struct SilentAfterStart {
    first: ChildCommand,
    then: ChildCommand,
    launches: std::sync::atomic::AtomicUsize,
}

impl voco_adapter::Launch for SilentAfterStart {
    fn launch(&self) -> futures::future::BoxFuture<'static, Result<voco_adapter::Channel, Error>> {
        let n = self
            .launches
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 0 {
            self.first.launch()
        } else {
            self.then.launch()
        }
    }
}

#[tokio::test]
async fn a_run_cancelled_during_its_handshake_ends_with_none_and_reaps_the_child() {
    for role in ["stt", "tts"] {
        let pid = PidFile::new(&format!("handshake-cancel-{role}"));
        let launcher = SilentAfterStart {
            first: faulty(role, "clean"),
            then: pid.command(role, "silent"),
            launches: std::sync::atomic::AtomicUsize::new(0),
        };
        let cancel = CancelToken::new();
        let mut events = if role == "stt" {
            let stt = AdapterStt::start(launcher, options()).await.unwrap();
            stt.run(stream::pending().boxed(), cancel.clone())
                .map(|e| e.map(|_| ()))
                .boxed()
        } else {
            let tts = AdapterTts::start(launcher, options()).await.unwrap();
            tts.run(stream::pending().boxed(), cancel.clone())
                .map(|e| e.map(|_| ()))
                .boxed()
        };
        let pid_path = pid.0.clone();
        let canceller = cancel.clone();
        let cancelled_at = tokio::spawn(async move {
            while !std::fs::read_to_string(&pid_path).is_ok_and(|pid| !pid.trim().is_empty()) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            canceller.cancel();
            Instant::now()
        });
        let first = tokio::time::timeout(GUARD, events.next()).await.unwrap();
        let ended = Instant::now();
        assert!(first.is_none(), "{role}: {first:?}");
        let cancelled = cancelled_at.await.unwrap();
        assert!(
            ended.saturating_duration_since(cancelled) < CANCEL_BOUND,
            "{role}: ended {:?} after the cancel",
            ended.saturating_duration_since(cancelled)
        );
        pid.assert_reaped(Duration::from_secs(5)).await;
    }
}

#[tokio::test]
async fn a_child_that_closes_its_input_at_once_times_out_after_the_failed_write() {
    let pid = PidFile::new("close-stdin-at-once");
    let timeout = Duration::from_millis(500);
    let stt = AdapterStt::start(
        pid.command("stt", "close_stdin_at_once"),
        options().reply_timeout(timeout),
    )
    .await
    .unwrap();
    let late = stream::once(async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        AudioFrame::new(vec![0.0; 160], 16000)
    })
    .boxed();
    let begun = Instant::now();
    let events = collect(stt.run(late, CancelToken::new())).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(backend_message(&events[0]).contains("timed out"));
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "{:?}",
        begun.elapsed()
    );
    pid.assert_reaped(Duration::from_secs(5)).await;
}

fn mid_text(kind: TextKind, text: &str) -> MidInput {
    MidInput::UserText {
        kind,
        text: text.into(),
        speculative: false,
    }
}

fn mid_input(
    text: &str,
    then: BoxStream<'static, Event<MidInput>>,
) -> BoxStream<'static, Event<MidInput>> {
    stream::iter(vec![
        Event::new(TurnId(4), 0, mid_text(TextKind::Partial, "ignored")),
        Event::new(TurnId(4), 1, mid_text(TextKind::Final, text)),
    ])
    .chain(then)
    .boxed()
}

#[tokio::test]
async fn the_sample_mid_runs_as_a_subprocess() {
    let mid = AdapterMid::start(sample("mid.py"), options())
        .await
        .unwrap();
    assert_eq!(
        mid.capabilities(),
        Capabilities::default().takes_text(true).emits_text(true)
    );
    let events = collect(mid.run(
        mid_input("h\u{e9}llo w\u{f6}rld", stream::empty().boxed()),
        CancelToken::new(),
    ))
    .await;
    let events: Vec<Event<MidOutput>> = events.into_iter().map(Result::unwrap).collect();
    let texts = ["echo: ", "h\u{e9}llo ", "w\u{f6}rld"];
    let mut expected: Vec<_> = texts
        .iter()
        .zip(0..)
        .map(|(text, seq)| {
            Event::new(
                TurnId(4),
                seq,
                MidOutput::TextDelta {
                    text: (*text).into(),
                },
            )
        })
        .collect();
    expected.push(Event::new(
        TurnId(4),
        3,
        MidOutput::Done {
            usage: Usage::new(2, 3),
        },
    ));
    assert_eq!(events, expected);
}

async fn mid_text_then_cancel(cancel_by_input: bool) {
    let trace = Trace::new(if cancel_by_input {
        "mid-by-input"
    } else {
        "mid-by-token"
    });
    let mid = AdapterMid::start(
        sample("mid.py").env("VOCO_SAMPLE_TRACE", &trace.0),
        options(),
    )
    .await
    .unwrap();
    trace.clear();
    let (input_tx, input_rx) = futures::channel::mpsc::unbounded();
    let cancel = CancelToken::new();
    let mut events = mid.run(
        mid_input(&"w ".repeat(500), input_rx.boxed()),
        cancel.clone(),
    );
    for _ in 0..3 {
        let event = tokio::time::timeout(GUARD, events.next()).await.unwrap();
        assert!(matches!(
            event,
            Some(Ok(Event {
                kind: MidOutput::TextDelta { .. },
                ..
            }))
        ));
    }
    let cancelled = Instant::now();
    let cancelled_at = unix_seconds(SystemTime::now());
    if cancel_by_input {
        input_tx
            .unbounded_send(Event::new(
                TurnId(4),
                2,
                MidInput::Cancel(CancelTarget::Turn(TurnId(4))),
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
                kind: MidOutput::TextDelta { .. },
                ..
            })
        )),
        "{rest:?}"
    );
    assert!(
        silent < CANCEL_BOUND,
        "text ran {silent:?} after the cancel"
    );
    let lines = trace.wait_for("exit", Duration::from_secs(2)).await;
    let seen: f64 = lines
        .iter()
        .find_map(|l| l.strip_prefix("cancel "))
        .unwrap_or_else(|| panic!("the child never saw a cancel: {lines:?}"))
        .parse()
        .unwrap();
    assert!(
        seen - cancelled_at < CANCEL_BOUND.as_secs_f64(),
        "the child stopped {:.3} s after the cancel",
        seen - cancelled_at
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("exit"),
        "the child must exit by itself, not be killed: {lines:?}"
    );
}

#[tokio::test]
async fn a_cancel_token_stops_the_sample_mid_within_100_ms() {
    mid_text_then_cancel(false).await;
}

#[tokio::test]
async fn a_cancel_input_stops_the_sample_mid_within_100_ms() {
    mid_text_then_cancel(true).await;
}

#[tokio::test]
async fn a_cancelled_mid_child_is_reaped() {
    let pid = PidFile::new("mid-cancelled");
    let mid = AdapterMid::start(pid.command("mid", "ignore_cancel"), options())
        .await
        .unwrap();
    let cancel = CancelToken::new();
    let mut events = mid.run(mid_input("x", stream::pending().boxed()), cancel.clone());
    let _ = tokio::time::timeout(GUARD, events.next()).await.unwrap();
    cancel.cancel();
    let _ = collect(events).await;
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_mid_child_killed_mid_turn_returns_an_error_and_is_reaped() {
    let pid = PidFile::new("mid-killed");
    let mid = AdapterMid::start(pid.command("mid", "die_mid_turn"), options())
        .await
        .unwrap();
    let begun = Instant::now();
    let events = collect(mid.run(
        mid_input("x", stream::pending().boxed()),
        CancelToken::new(),
    ))
    .await;
    assert!(begun.elapsed() < Duration::from_secs(10));
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events[0].is_ok(), "{events:?}");
    let message = backend_message(&events[1]);
    assert!(message.contains("closed its output"), "{message}");
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_mid_child_that_hangs_after_the_input_ends_times_out_and_is_reaped() {
    let pid = PidFile::new("mid-hang");
    let mid = AdapterMid::start(
        pid.command("mid", "hang_after_end"),
        options().reply_timeout(Duration::from_millis(300)),
    )
    .await
    .unwrap();
    let events = collect(mid.run(stream::empty().boxed(), CancelToken::new())).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(backend_message(&events[0]).contains("timed out"));
    pid.assert_reaped(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_child_with_the_wrong_role_is_refused() {
    for name in ["stt.py", "tts.py"] {
        let message =
            backend_message(&AdapterMid::start(sample(name), options()).await.map(|_| ()));
        assert!(message.contains("expected role mid"), "{name}: {message}");
    }
}

const MID_HELLO: &str = r#"{"v":1,"type":"hello","role":"mid"}"#;
const MID_TEXT: &str = r#"{"v":1,"type":"user_text","turn_id":4,"seq":0,"text_kind":"final","text":"a b","speculative":false}"#;

#[tokio::test]
async fn the_sample_mid_exits_with_status_0_after_end_and_after_cancel_with_stdin_open() {
    for lines in [
        vec![MID_HELLO, MID_TEXT, END],
        vec![MID_HELLO, MID_TEXT, CANCEL],
        vec![MID_HELLO, END],
    ] {
        let status = sample_exit_status("mid.py", &lines).await;
        assert!(status.success(), "{lines:?}: {status:?}");
    }
}
