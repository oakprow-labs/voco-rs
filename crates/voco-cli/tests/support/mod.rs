//! Fake stages for tokio's paused clock, and the recorded files they talk about.
#![allow(dead_code, clippy::panic, clippy::unwrap_used)]

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::stream::{self, BoxStream};
use futures::{FutureExt, StreamExt};
use tokio::time::Instant;
use voco_cli::{CliError, Command, Stages, TalkOptions, parse, talk};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput,
    ScriptedMid, Stt, SttEvent, Tts, TtsInput, TtsOutput, TurnId, Usage,
};
use voco_test_sse::Step;
use voco_testdata::{Audio, SynthSpec, read_wav, synthesize, write_wav};
use voco_vad::{Vad, VadError};

/// The rate of the recording.
pub const RATE: u32 = 48_000;
/// Samples of the recording in a millisecond.
pub const MS: usize = 48;

pub fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Scores a 10 ms frame as speech when its first sample is loud.
pub struct LoudVad;

impl Vad for LoudVad {
    fn sample_rate(&self) -> u32 {
        16_000
    }
    fn frame_len(&self) -> usize {
        160
    }
    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        Ok(if frame[0].abs() > 0.1 { 1.0 } else { 0.0 })
    }
    fn reset(&mut self) {}
}

/// Refuses every frame.
pub struct BrokenVad;

impl Vad for BrokenVad {
    fn sample_rate(&self) -> u32 {
        16_000
    }
    fn frame_len(&self) -> usize {
        160
    }
    fn process(&mut self, _: &[f32]) -> Result<f32, VadError> {
        Err(VadError::NonFiniteSample { index: 7 })
    }
    fn reset(&mut self) {}
}

/// Refuses its first frame and then scores like [`LoudVad`].
#[derive(Default)]
pub struct WakingVad {
    awake: bool,
}

impl Vad for WakingVad {
    fn sample_rate(&self) -> u32 {
        LoudVad.sample_rate()
    }
    fn frame_len(&self) -> usize {
        LoudVad.frame_len()
    }
    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        if std::mem::replace(&mut self.awake, true) {
            LoudVad.process(frame)
        } else {
            BrokenVad.process(frame)
        }
    }
    fn reset(&mut self) {}
}

type Listen = dyn Fn(usize, BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync;

/// Answers run number `n` with a function's stream.
pub struct FakeStt {
    listen: Box<Listen>,
    runs: AtomicUsize,
}

impl Stt for FakeStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_audio(true).emits_text(true)
    }
    fn run(&self, audio: BoxStream<'static, AudioFrame>, _: CancelToken) -> EventStream<SttEvent> {
        (self.listen)(self.runs.fetch_add(1, Ordering::SeqCst), audio)
    }
}

pub fn stt(
    listen: impl Fn(usize, BoxStream<'static, AudioFrame>) -> EventStream<SttEvent>
    + Send
    + Sync
    + 'static,
) -> Arc<FakeStt> {
    Arc::new(FakeStt {
        listen: Box::new(listen),
        runs: AtomicUsize::new(0),
    })
}

pub fn heard(text: impl Into<String>) -> SttEvent {
    SttEvent::Final {
        text: text.into(),
        start_ms: 0,
        end_ms: 0,
    }
}

/// Emits `event` as the only one of its run.
pub fn only(event: impl Future<Output = SttEvent> + Send + 'static) -> EventStream<SttEvent> {
    event
        .map(|event| Ok(Event::new(TurnId(0), 0, event)))
        .into_stream()
        .boxed()
}

/// Hears the `n`th of `texts` in run `n`, once the audio has ended.
pub fn hears(texts: &'static [&'static str]) -> Arc<FakeStt> {
    stt(move |run, audio| {
        only(
            audio
                .for_each(|_| async {})
                .map(move |()| heard(texts[run])),
        )
    })
}

/// Tells how many milliseconds of loud audio it got.
pub fn measures() -> Arc<FakeStt> {
    stt(|_, audio| {
        let loud = audio.fold(0, |loud, frame| async move {
            loud + frame.samples.iter().filter(|s| s.abs() > 0.25).count()
        });
        only(loud.map(|loud| heard(format!("{} ms", (loud as f64 / 16.0).round()))))
    })
}

/// Answers in two phrases that hold the question.
pub fn polite() -> Arc<ScriptedMid> {
    Arc::new(ScriptedMid::new(|text| {
        vec![format!("You said {text}."), " Good".into(), "bye.".into()]
    }))
}

type Script = BoxStream<'static, Result<MidOutput, Error>>;

/// Answers the question of run number `n` with a function's stream.
pub struct FakeMid {
    reply: Box<dyn Fn(usize) -> Script + Send + Sync>,
    runs: AtomicUsize,
}

impl Mid for FakeMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_text(true)
    }
    fn run(
        &self,
        mut input: BoxStream<'static, Event<MidInput>>,
        _: CancelToken,
    ) -> EventStream<MidOutput> {
        let reply = (self.reply)(self.runs.fetch_add(1, Ordering::SeqCst));
        async move { input.next().await.unwrap().turn_id }
            .map(|turn| {
                reply
                    .zip(stream::iter(0..))
                    .map(move |(event, seq)| Ok(Event::new(turn, seq, event?)))
            })
            .flatten_stream()
            .boxed()
    }
}

pub fn mid(reply: impl Fn(usize) -> Script + Send + Sync + 'static) -> Arc<FakeMid> {
    Arc::new(FakeMid {
        reply: Box::new(reply),
        runs: AtomicUsize::new(0),
    })
}

pub fn text(text: &str) -> Result<MidOutput, Error> {
    Ok(MidOutput::TextDelta { text: text.into() })
}

pub fn done() -> Result<MidOutput, Error> {
    Ok(MidOutput::Done {
        usage: Usage::default(),
    })
}

/// Speaks each phrase as this many milliseconds of samples at 0.5.
pub struct Voice(pub usize);

impl Tts for Voice {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_text(true).emits_audio(true)
    }
    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        _: CancelToken,
    ) -> EventStream<TtsOutput> {
        let samples = self.0 * MS;
        let mut said = 0;
        input
            .zip(stream::iter(0..))
            .map(move |(event, seq)| {
                let kind = match event.kind {
                    TtsInput::Text { delta } => {
                        let range = said..said + delta.len();
                        said = range.end;
                        TtsOutput::Audio {
                            frame: AudioFrame::new(vec![0.5; samples], RATE),
                            covers_text_range: range,
                        }
                    }
                    _ => TtsOutput::Done,
                };
                Ok(Event::new(event.turn_id, seq, kind))
            })
            .boxed()
    }
}

/// Runs the program inside the test, with only these variables set. Returns its exit code and what
/// it wrote.
pub async fn voco(line: &[&str], variables: &[(&str, &str)]) -> (u8, String, String) {
    let set = |name: &str| {
        let variable = variables.iter().find(|(known, _)| *known == name);
        variable.map(|(_, value)| OsString::from(value))
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = voco_cli::run(line, set, &mut out, &mut err).await;
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (code, text(out), text(err))
}

/// Runs the built program. Of the variables that it reads, only these are set.
pub fn binary(line: &[OsString], variables: &[(&str, &str)]) -> Output {
    let mut program = Process::new(env!("CARGO_BIN_EXE_voco"));
    for name in [
        "VOCO_STT_WENET_DIR",
        "VOCO_PHONON_DIR",
        "VOCO_LLM_API_KEY",
        "RAYON_NUM_THREADS",
    ] {
        program.env_remove(name);
    }
    let variables = variables.iter().copied();
    program.args(line).envs(variables).output().unwrap()
}

/// Writes a clip with a second of something that the real voice detector takes for speech.
pub fn write_speech(path: &Path) {
    let spec = SynthSpec::new(16_000, ms(1600)).with_speech(ms(300), ms(1300));
    std::fs::write(path, write_wav(&synthesize(&spec).unwrap().audio)).unwrap();
}

/// A reply of an OpenAI-compatible server that streams these pieces of text.
pub fn reply(pieces: &[&str]) -> voco_test_sse::Script {
    let mut steps: Vec<_> = pieces
        .iter()
        .map(|text| {
            Step::send(&format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":{text:?}}}}}]}}\n\n"
            ))
        })
        .collect();
    steps.push(Step::send("data: [DONE]\n\n"));
    voco_test_sse::Script::sse(steps)
}

/// A new directory of the test's own in the target directory.
pub fn folder(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("voco-cli-{test}"));
    if folder.exists() {
        std::fs::remove_dir_all(&folder).unwrap();
    }
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Writes a file of `total` milliseconds that is loud in the given spans of milliseconds.
pub fn question(path: &Path, rate: u32, total: u32, loud: &[(u32, u32)]) {
    let at = |ms: u32| ms as usize * rate as usize / 1000;
    let mut samples = vec![0.0; at(total)];
    for &(from, to) in loud {
        samples[at(from)..at(to)].fill(0.5);
    }
    let audio = Audio {
        sample_rate: rate,
        samples,
    };
    std::fs::write(path, write_wav(&audio)).unwrap();
}

/// A talk about `files`, each a second of speech, that records its replies in `reply.wav`.
pub fn talk_about(folder: &Path, files: &[&str]) -> TalkOptions {
    let mut line = vec!["talk".into(), "--mid".into(), "echo".into()];
    for file in files {
        question(&folder.join(file), RATE, 1000, &[(0, 1000)]);
        line.extend(["--in".into(), folder.join(file).into_os_string()]);
    }
    line.extend(["--out".into(), folder.join("reply.wav").into_os_string()]);
    match parse(line).unwrap() {
        Command::Talk(options) => options,
        other => panic!("{other:?}"),
    }
}

pub struct Outcome {
    pub result: Result<(), CliError>,
    pub out: String,
    pub err: String,
    /// How long the talk took, in milliseconds.
    pub took: u64,
}

impl Outcome {
    pub fn code(&self) -> u8 {
        self.result
            .as_ref()
            .map_or_else(CliError::exit_code, |()| 0)
    }
    pub fn message(&self) -> String {
        self.result.as_ref().unwrap_err().to_string()
    }
}

/// Talks with the loudness of the audio as the voice activity.
pub async fn run_talk(
    options: &TalkOptions,
    stt: Arc<dyn Stt>,
    mid: Arc<dyn Mid>,
    voice: Voice,
) -> Outcome {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let stages = Stages::new(stt, mid, Arc::new(voice));
    let result = talk(options, stages, LoudVad, &mut out, &mut err).await;
    Outcome {
        result,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
        took: started.elapsed().as_millis() as u64,
    }
}

/// The recording of a talk.
pub fn recording(options: &TalkOptions) -> Vec<f32> {
    recording_at(options.output.as_ref().unwrap())
}

pub fn recording_at(path: &Path) -> Vec<f32> {
    let audio = read_wav(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(audio.sample_rate, RATE);
    audio.samples
}

/// The spans of the recording that are not silent, as the first sample and the one after the
/// last. Every sample in them must have the value the voice gave it.
pub fn spoken(recording: &[f32]) -> Vec<(usize, usize)> {
    assert!(recording.iter().all(|s| [0.0, 0.5].contains(s)));
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, _) in recording.iter().enumerate().filter(|(_, s)| **s != 0.0) {
        match spans.last_mut() {
            Some((_, end)) if *end == at => *end += 1,
            _ => spans.push((at, at + 1)),
        }
    }
    spans
}

/// A terminal that has gone away.
pub struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
