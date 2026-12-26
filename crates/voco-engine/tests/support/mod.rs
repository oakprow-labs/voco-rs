//! Fakes on tokio's paused clock: a device whose callbacks run every 10 ms, 5 ms out of
//! step with the engine's own ticks, and stages scripted in milliseconds.
#![allow(dead_code, clippy::unwrap_used)]

mod echo;
pub mod interrupting;

use std::future::{Future, pending};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream::{self, BoxStream};
use futures::{FutureExt, StreamExt};
use tokio::time::{Instant, sleep, timeout};
use voco_aec::PassthroughAec;
use voco_audio::{AudioEngine, DeviceConfig, EngineConfig, FakeDevice, PlaybackBuffer};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, History, LatencyRow, Mid,
    MidInput, MidOutput, Stt, SttEvent, TextKind, Tts, TtsInput, TtsOutput, TurnId, TurnTrace,
    Usage,
};
use voco_engine::{
    EngineEvent, EngineOptions, EngineStage, FullDuplexEngine, HalfDuplexEngine, TurnOutcome,
};
use voco_vad::{EndpointerConfig, Vad, VadError};

pub use echo::*;

pub const RATE: u32 = 16_000;
pub const FRAME: usize = 160;

/// Whether these tests are about the full-duplex engine.
const FULL_DUPLEX: bool = matches!(
    env!("CARGO_CRATE_NAME").as_bytes(),
    b"full_duplex" | b"overlap" | b"interruption" | b"short_interruption"
);

/// The queue between the device and the engine holds 2000 ms.
pub const TOO_MUCH: u64 = 2010;

pub fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Scores a 10 ms frame as speech when its first sample is loud, and fails on a NaN.
pub struct LoudVad;

impl Vad for LoudVad {
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn frame_len(&self) -> usize {
        FRAME
    }
    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        if frame[0].is_nan() {
            return Err(VadError::NonFiniteSample { index: 0 });
        }
        Ok(if frame[0].abs() > 0.1 { 1.0 } else { 0.0 })
    }
    fn reset(&mut self) {}
}

/// Counts the runs of a stage that still exist, and keeps their cancel tokens.
#[derive(Clone, Default)]
pub struct Runs {
    live: Arc<AtomicUsize>,
    tokens: Arc<Mutex<Vec<CancelToken>>>,
}

struct Live(Arc<AtomicUsize>);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Runs {
    fn track<T: Send + 'static>(
        &self,
        cancel: CancelToken,
        events: EventStream<T>,
    ) -> EventStream<T> {
        self.live.fetch_add(1, Ordering::SeqCst);
        self.tokens.lock().unwrap().push(cancel);
        let live = Live(Arc::clone(&self.live));
        events.inspect(move |_| _ = &live).boxed()
    }
    pub fn live(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }
    pub fn started(&self) -> usize {
        self.tokens.lock().unwrap().len()
    }
    pub fn all_cancelled(&self) -> bool {
        self.tokens.lock().unwrap().iter().all(|t| t.is_cancelled())
    }
}

/// The outcome of a stage that went quiet for `limit` milliseconds.
pub fn timed_out(stage: EngineStage, limit: u64) -> TurnOutcome {
    TurnOutcome::TimedOut {
        stage,
        limit: ms(limit),
    }
}

type Run<I, O> = dyn Fn(usize, BoxStream<'static, I>) -> EventStream<O> + Send + Sync;

/// A stage that answers run number `n` with a function's stream.
pub struct Fake<I, O> {
    run: Box<Run<I, O>>,
    caps: Capabilities,
    pub runs: Runs,
}

impl<I, O: Send + 'static> Fake<I, O> {
    fn start(&self, input: BoxStream<'static, I>, cancel: CancelToken) -> EventStream<O> {
        let events = (self.run)(self.runs.started(), input);
        self.runs.track(cancel, events)
    }
}

pub type FakeStt = Fake<AudioFrame, SttEvent>;
pub type FakeMid = Fake<Event<MidInput>, MidOutput>;
pub type FakeTts = Fake<Event<TtsInput>, TtsOutput>;

impl Stt for FakeStt {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }
    fn run(&self, i: BoxStream<'static, AudioFrame>, c: CancelToken) -> EventStream<SttEvent> {
        self.start(i, c)
    }
}

impl Mid for FakeMid {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }
    fn run(
        &self,
        i: BoxStream<'static, Event<MidInput>>,
        c: CancelToken,
    ) -> EventStream<MidOutput> {
        self.start(i, c)
    }
}

impl Tts for FakeTts {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }
    fn run(
        &self,
        i: BoxStream<'static, Event<TtsInput>>,
        c: CancelToken,
    ) -> EventStream<TtsOutput> {
        self.start(i, c)
    }
}

pub fn stt(
    run: impl Fn(usize, BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync + 'static,
) -> Arc<FakeStt> {
    Arc::new(Fake {
        run: Box::new(run),
        caps: Capabilities::default().takes_audio(true).emits_text(true),
        runs: Runs::default(),
    })
}

pub fn mid(
    run: impl Fn(usize, BoxStream<'static, Event<MidInput>>) -> EventStream<MidOutput>
    + Send
    + Sync
    + 'static,
) -> Arc<FakeMid> {
    Arc::new(Fake {
        run: Box::new(run),
        caps: Capabilities::default().takes_text(true).emits_text(true),
        runs: Runs::default(),
    })
}

pub fn tts(
    run: impl Fn(usize, BoxStream<'static, Event<TtsInput>>) -> EventStream<TtsOutput>
    + Send
    + Sync
    + 'static,
) -> Arc<FakeTts> {
    tts_with(
        Capabilities::default().takes_text(true).emits_audio(true),
        run,
    )
}

pub fn tts_with(
    caps: Capabilities,
    run: impl Fn(usize, BoxStream<'static, Event<TtsInput>>) -> EventStream<TtsOutput>
    + Send
    + Sync
    + 'static,
) -> Arc<FakeTts> {
    Arc::new(Fake {
        run: Box::new(run),
        caps,
        runs: Runs::default(),
    })
}

pub fn backend(text: &str) -> Error {
    Error::Backend(text.into())
}

/// Waits for `start`, then emits each item after its own delay, numbered from 0, and ends.
pub fn timed<T: Send + 'static>(
    start: impl Future<Output = TurnId> + Send + 'static,
    items: Vec<(u64, Result<T, Error>)>,
) -> EventStream<T> {
    start
        .map(move |turn| {
            stream::iter(items.into_iter().zip(0..)).then(move |((delay, item), seq)| async move {
                sleep(ms(delay)).await;
                item.map(|kind| Event::new(turn, seq, kind))
            })
        })
        .flatten_stream()
        .boxed()
}

/// Reads all the audio, so that what follows is timed from the end of the utterance.
pub async fn drained(audio: BoxStream<'static, AudioFrame>) -> TurnId {
    audio.for_each(|_| async {}).await;
    TurnId(0)
}

pub fn heard(text: &str) -> SttEvent {
    SttEvent::Final {
        text: text.into(),
        start_ms: 0,
        end_ms: 0,
    }
}

pub fn partial(text: &str) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len: 0,
    }
}

/// Answers `text` 50 ms after the audio closes.
pub fn answering_stt(text: &'static str) -> Arc<FakeStt> {
    stt(move |_, audio| timed(drained(audio), vec![(50, Ok(heard(text)))]))
}

/// Answers "hi" as [`answering_stt`] does, and collects the audio of every run.
pub fn recording_stt() -> (Arc<FakeStt>, Arc<Mutex<Vec<f32>>>) {
    let samples = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&samples);
    let stt = stt(move |_, audio| {
        let log = Arc::clone(&log);
        let audio = audio
            .inspect(move |frame| log.lock().unwrap().extend_from_slice(&frame.samples))
            .boxed();
        timed(drained(audio), vec![(50, Ok(heard("hi")))])
    });
    (stt, samples)
}

/// Waits for the first input and returns its turn.
pub async fn asked<T>(mut input: BoxStream<'static, Event<T>>) -> TurnId {
    input.next().await.unwrap().turn_id
}

pub fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta { text: text.into() }
}

pub fn done() -> MidOutput {
    MidOutput::Done {
        usage: Usage::default(),
    }
}

/// Replies "Hello there. Bye." with the first text after 100 ms.
pub fn replying_mid() -> Arc<FakeMid> {
    mid(|_, input| {
        timed(
            asked(input),
            vec![
                (100, Ok(delta("Hello there. "))),
                (50, Ok(delta("Bye."))),
                (10, Ok(done())),
            ],
        )
    })
}

/// Answers every utterance with nothing, at once.
pub fn quiet_mid() -> Arc<FakeMid> {
    mid(|_, input| timed(asked(input), vec![(0, Ok(done()))]))
}

/// Speaks each phrase as `samples` samples at `rate`, `delay` ms after it arrives.
pub fn voice(
    input: BoxStream<'static, Event<TtsInput>>,
    delay: u64,
    samples: usize,
    rate: u32,
) -> EventStream<TtsOutput> {
    input
        .scan((0, 0), move |(offset, seq), event| {
            let kind = match event.kind {
                TtsInput::Text { delta } => {
                    let range = *offset..*offset + delta.len();
                    *offset = range.end;
                    TtsOutput::Audio {
                        frame: AudioFrame::new(vec![0.5; samples], rate),
                        covers_text_range: range,
                    }
                }
                _ => TtsOutput::Done,
            };
            let out = Event::new(event.turn_id, *seq, kind);
            *seq += 1;
            async move {
                sleep(ms(delay)).await;
                Some(Ok(out))
            }
        })
        .boxed()
}

/// Speaks 100 ms of audio per phrase, 80 ms after it arrives.
pub fn speaking_tts() -> Arc<FakeTts> {
    tts(|_, input| voice(input, 80, 1600, RATE))
}

/// A voice that speaks `phrases` phrases of 500 ms at `rate` and fails 1.5 s after the last.
pub fn fails_late(phrases: usize, rate: u32) -> Arc<FakeTts> {
    tts(move |_, input| {
        let broken = stream::once(async {
            sleep(ms(1500)).await;
            Err(backend("x"))
        });
        voice(input, 80, rate as usize / 2, rate)
            .take(phrases)
            .chain(broken)
            .boxed()
    })
}

pub fn hang<T: Send + 'static>() -> EventStream<T> {
    stream::pending().boxed()
}

/// Emits nothing and ends after `delay` ms.
pub fn ends_after<T: Send + 'static>(delay: u64) -> EventStream<T> {
    stream::once(async move { sleep(ms(delay)).await })
        .filter_map(|()| std::future::ready(None))
        .boxed()
}

pub fn options() -> EngineOptions {
    EngineOptions::default()
        .with_endpointer(EndpointerConfig::default().with_min_speech(ms(100)))
        .with_listen_delay(ms(200))
}

/// The kinds of engine there are to test.
pub enum Engine<V: Vad> {
    Half(HalfDuplexEngine<V>),
    Full(FullDuplexEngine<V, PassthroughAec>),
    Cleaning(FullDuplexEngine<V, FakeAec>),
}

impl<V: Vad> Engine<V> {
    /// The kind that the tests of this file are about.
    pub fn new(
        stt: Arc<dyn Stt>,
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        vad: V,
        options: EngineOptions,
    ) -> Result<Self, Error> {
        if FULL_DUPLEX {
            let aec = PassthroughAec::default();
            FullDuplexEngine::new(stt, mid, tts, vad, aec, options).map(Self::Full)
        } else {
            HalfDuplexEngine::new(stt, mid, tts, vad, options).map(Self::Half)
        }
    }

    pub async fn run(
        &mut self,
        audio: &mut AudioEngine,
        stop: &CancelToken,
        on_event: impl FnMut(EngineEvent),
    ) -> Result<History, Error> {
        match self {
            Self::Half(engine) => engine.run(audio, stop, on_event).await,
            Self::Full(engine) => engine.run(audio, stop, on_event).await,
            Self::Cleaning(engine) => engine.run(audio, stop, on_event).await,
        }
    }
}

/// An engine for tests that look only at how it listens.
pub fn build<V: Vad>(
    stt: Arc<dyn Stt>,
    vad: V,
    options: EngineOptions,
) -> Result<Engine<V>, Error> {
    Engine::new(stt, quiet_mid(), speaking_tts(), vad, options)
}

pub struct Setup {
    pub stt: Arc<dyn Stt>,
    pub mid: Arc<dyn Mid>,
    pub tts: Arc<dyn Tts>,
    pub options: EngineOptions,
    /// Spans of loud input in milliseconds of device time.
    pub speech: Vec<(u64, u64)>,
    pub device_rate: u32,
    /// The device stops calling back after this many milliseconds.
    pub device_dies: u64,
    /// The time from which it calls back again.
    pub device_returns: u64,
    /// The microphone runs for this long before the engine does.
    pub captured_before: u64,
    /// From this time on, the device delivers this many milliseconds of audio at once.
    pub burst: Option<(u64, u64)>,
    /// Someone other than the engine drops the queued playback at this time.
    pub flushed_at: Option<u64>,
    pub input: Option<fn(u64) -> f32>,
    /// How loud the microphone hears the speaker.
    pub echo: f32,
    /// Runs a full-duplex engine with this echo canceller.
    pub aec: Option<FakeAec>,
    /// The queues between the device and the engine.
    pub queues: EngineConfig,
    /// The engine's stop token.
    pub stop: CancelToken,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            stt: answering_stt("hi"),
            mid: quiet_mid(),
            tts: speaking_tts(),
            options: options(),
            speech: vec![(1000, 2000)],
            device_rate: RATE,
            device_dies: u64::MAX,
            device_returns: u64::MAX,
            captured_before: 0,
            burst: None,
            flushed_at: None,
            input: None,
            echo: 0.0,
            aec: None,
            queues: EngineConfig::default(),
            stop: CancelToken::new(),
        }
    }
}

/// The default conversation with a middle that has something to say.
pub fn talking() -> Setup {
    Setup {
        mid: replying_mid(),
        ..Setup::default()
    }
}

pub struct Outcome {
    /// Events with the milliseconds at which they were reported.
    pub events: Vec<(u64, EngineEvent)>,
    pub history: History,
    pub ended_ms: u64,
    pub played: Vec<f32>,
    pub playback: PlaybackBuffer,
}

/// When the stop token is set.
pub enum Stop {
    Never,
    At(u64),
    /// Within a few milliseconds of the condition becoming true.
    Once(Box<dyn Fn() -> bool + Send>),
}

impl Setup {
    /// Runs the engine and stops it at `stop_ms`.
    pub async fn run(self, stop_ms: u64) -> Outcome {
        let outcome = self.run_until(Stop::At(stop_ms), u64::MAX).await;
        assert!(
            outcome.ended_ms <= stop_ms + 10,
            "stopped at {} for {stop_ms}",
            outcome.ended_ms
        );
        outcome
    }

    /// Runs the engine, sets its stop token as `stop_when` says and drops it at `drop_ms`.
    pub async fn run_until(self, stop_when: Stop, drop_ms: u64) -> Outcome {
        let speech = self.speech;
        let rate = u64::from(self.device_rate);
        let input = self.input;
        let period = (self.device_rate / 100) as usize;
        let mut device = FakeDevice::new(DeviceConfig::new(self.device_rate, period))
            .with_recording()
            .with_input_fn(move |index| match input {
                Some(input) => input(index),
                None => {
                    let at = index * 1000 / rate;
                    let loud = speech.iter().any(|&(from, to)| (from..to).contains(&at));
                    if loud { 0.5 } else { 0.0 }
                }
            });
        let mut room = Room {
            device: &mut device,
            echo: self.echo,
        };
        let mut audio = AudioEngine::start(&mut room, self.queues).unwrap();
        let playback = audio.playback();
        device.advance(ms(self.captured_before));
        let (stt, mid, tts, options) = (self.stt, self.mid, self.tts, self.options);
        let mut engine = match self.aec {
            Some(aec) => {
                FullDuplexEngine::new(stt, mid, tts, LoudVad, aec, options).map(Engine::Cleaning)
            }
            None => Engine::new(stt, mid, tts, LoudVad, options),
        }
        .unwrap();
        let origin = Instant::now();
        let now = move || origin.elapsed().as_millis() as u64;
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&events);
        let stop = self.stop;
        let silent = self.device_dies..self.device_returns;
        let mut burst = self.burst;
        let mut flush = self.flushed_at;
        let queued = audio.playback();
        let world = async {
            sleep(ms(5)).await;
            device.advance(Duration::ZERO);
            loop {
                sleep(ms(10)).await;
                if flush.take_if(|at| now() >= *at).is_some() {
                    queued.flush();
                }
                if !silent.contains(&now()) {
                    let due = burst.take_if(|(at, _)| now() >= *at);
                    device.advance(ms(due.map_or(10, |(_, length)| length)));
                }
            }
        };
        let stopper = async {
            match stop_when {
                Stop::Never => pending::<()>().await,
                Stop::At(at) => sleep(ms(at)).await,
                Stop::Once(due) => {
                    while !due() {
                        sleep(ms(5)).await;
                    }
                }
            }
            stop.cancel();
            pending::<()>().await;
        };
        let run = engine.run(&mut audio, &stop, move |event| {
            log.lock().unwrap().push((now(), event));
        });
        let run = timeout(ms(drop_ms.min(1_000_000)), run);
        let history = tokio::select! {
            // In a fixed order, or things due at the same millisecond would run in a random one.
            // The engine is last: a stage that never pauses uses up the time all three share.
            biased;
            () = world => unreachable!(),
            () = stopper => unreachable!(),
            result = run => result.map(|history| history.unwrap()).unwrap_or_default(),
        };
        let ended_ms = now();
        device.advance(ms(500));
        Outcome {
            events: std::mem::take(&mut *events.lock().unwrap()),
            history,
            ended_ms,
            played: device.output().to_vec(),
            playback,
        }
    }
}

impl Outcome {
    /// When each turn started.
    pub fn starts(&self) -> Vec<u64> {
        self.events
            .iter()
            .filter(|(_, event)| matches!(event, EngineEvent::TurnStarted { .. }))
            .map(|(at, _)| *at)
            .collect()
    }
    /// The transcripts reported for a turn, with their times.
    pub fn transcripts(&self, turn: u64) -> Vec<(u64, TextKind, &str)> {
        self.events
            .iter()
            .filter_map(|(at, event)| match event {
                EngineEvent::Transcript {
                    turn_id,
                    kind,
                    text,
                } if turn_id.0 == turn => Some((*at, *kind, text.as_str())),
                _ => None,
            })
            .collect()
    }
    /// When each turn ended, how, and its latency trace.
    pub fn turns(&self) -> Vec<(u64, u64, TurnOutcome, TurnTrace)> {
        self.events
            .iter()
            .filter_map(|(at, event)| match event {
                EngineEvent::TurnEnded {
                    turn_id,
                    outcome,
                    trace,
                    ..
                } => Some((*at, turn_id.0, outcome.clone(), trace.unwrap())),
                _ => None,
            })
            .collect()
    }
    pub fn outcomes(&self) -> Vec<TurnOutcome> {
        self.turns().into_iter().map(|turn| turn.2).collect()
    }
    pub fn phrases(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter_map(|(_, event)| match event {
                EngineEvent::AgentText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
    pub fn said(&self) -> String {
        self.phrases().concat()
    }
    pub fn history(&self) -> Vec<(&str, bool)> {
        self.history
            .entries()
            .iter()
            .map(|entry| (entry.text.as_str(), entry.interrupted))
            .collect()
    }
    pub fn capture_lost(&self) -> Vec<(u64, EngineEvent)> {
        self.events
            .iter()
            .filter(|(_, e)| matches!(e, EngineEvent::CaptureLost { .. }))
            .cloned()
            .collect()
    }
    pub fn loud(&self) -> usize {
        self.played.iter().filter(|s| s.abs() > 0.1).count()
    }
}

pub fn row(trace: &TurnTrace, row: LatencyRow) -> Option<u64> {
    trace.row(row).map(|value| value.as_millis() as u64)
}
