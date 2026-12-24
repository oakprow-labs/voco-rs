use std::cell::RefCell;
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use tokio::time::{Instant, MissedTickBehavior, interval};
use voco_audio::{AudioEngine, AudioError, DeviceConfig, EngineConfig, FakeDevice, Resampler};
use voco_core::{CancelToken, Mid, Stt, Tts};
use voco_engine::{EngineEvent, EngineOptions, HalfDuplexEngine, TurnOutcome};
use voco_testdata::{Audio, read_audio, write_wav};
use voco_vad::Vad;

use crate::print::Printer;
use crate::{CliError, TalkOptions};

/// How often the device is moved on.
const TICK: Duration = Duration::from_millis(10);

/// The stages that a talk runs over.
#[non_exhaustive]
pub struct Stages {
    /// Speech to text.
    pub stt: Arc<dyn Stt>,
    /// The middle, which decides what the agent says.
    pub mid: Arc<dyn Mid>,
    /// Text to speech.
    pub tts: Arc<dyn Tts>,
}

impl Stages {
    /// Puts three stages together.
    pub fn new(stt: Arc<dyn Stt>, mid: Arc<dyn Mid>, tts: Arc<dyn Tts>) -> Self {
        Self { stt, mid, tts }
    }
}

fn failed(why: impl Display) -> CliError {
    CliError::Failed(why.to_string())
}

/// Holds a talk in which the recordings of `options` are what the user says.
///
/// Each recording is played in real time into a [`FakeDevice`] that a [`HalfDuplexEngine`]
/// listens on. The next one starts, or the talk ends, once no turn is open and the silence has
/// lasted longer than the longest that a turn can be held open. What was said goes to `out` and
/// what went wrong to `err`. The model directories and the middle in `options` are not looked
/// at: `stages` are used.
///
/// It must run on a tokio runtime with time enabled.
///
/// # Errors
///
/// Returns [`CliError::Usage`] if the output file is one of the recordings, and
/// [`CliError::Failed`] if a file cannot be used, the engine refuses a stage, `out` cannot be
/// written, the time limit is reached, a recording gets no whole reply, a turn fails or gets an
/// empty reply, or audio is lost.
pub async fn talk<V: Vad>(
    options: &TalkOptions,
    stages: Stages,
    vad: V,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    let format = DeviceConfig::default();
    let recordings = options
        .inputs
        .iter()
        .map(|path| Ok((path.as_path(), load(path, format.sample_rate)?)))
        .collect::<Result<Vec<_>, _>>()?;
    let settings = EngineOptions::default();
    let hold = &settings.hold;
    let pauses = Pauses {
        silence: hold.extended_hold().min(hold.safety_timeout()),
        after_reply: settings.listen_delay,
    };
    let mut engine =
        HalfDuplexEngine::new(stages.stt, stages.mid, stages.tts, vad, settings).map_err(failed)?;

    let (microphone, input) = microphone();
    let mut device = FakeDevice::new(format).with_input_fn(input);
    // Created before the talk, which would be lost if the file could not be written after it.
    let output = match &options.output {
        None => None,
        Some(path) => {
            device = device.with_recording();
            Some((path, create(path, &options.inputs)?))
        }
    };
    let mut audio =
        AudioEngine::start(&mut device, EngineConfig::default()).map_err(audio_failed)?;

    let stop = CancelToken::new();
    let progress = RefCell::new(Progress::new(Printer::new(out, err)));
    let feed = feed(
        &mut device,
        recordings,
        microphone,
        pauses,
        options.time_limit,
        &progress,
        &stop,
    );
    let conversation = async {
        let ended = engine
            .run(&mut audio, &stop, |event| {
                let mut progress = progress.borrow_mut();
                progress.follow(&event);
                if progress.written.is_err() {
                    stop.cancel();
                }
            })
            .await;
        stop.cancel();
        ended
    };
    let (fed, ended) = futures::join!(feed, conversation);

    if let Some((path, mut file)) = output {
        // The device holds back the buffer that is still playing.
        device.advance(TICK);
        let audio = Audio {
            sample_rate: format.sample_rate,
            samples: device.output().to_vec(),
        };
        file.write_all(&write_wav(&audio))
            .map_err(|e| unwritable(path, &e))?;
    }
    let Progress {
        written, trouble, ..
    } = progress.into_inner();
    written.map_err(|e| failed(format!("cannot write the talk: {e}")))?;
    ended.map_err(failed)?;
    let unanswered = fed?;
    if !unanswered.is_empty() {
        return Err(failed(format!("no reply to {}", unanswered.join(", "))));
    }
    if trouble {
        return Err(failed("a part of the talk went wrong"));
    }
    Ok(())
}

/// Reads a recording and converts it to `rate`.
fn load(path: &Path, rate: u32) -> Result<Vec<f32>, CliError> {
    let bytes =
        fs::read(path).map_err(|e| failed(format!("cannot read {}: {e}", path.display())))?;
    let unusable = |why: &dyn Display| {
        failed(format!(
            "cannot use {}: {why}. voco reads mono 16-bit WAV (PCM) and mono 16-bit FLAC",
            path.display()
        ))
    };
    let audio = read_audio(&bytes).map_err(|e| unusable(&e))?;
    let resample = || {
        let mut resampler = Resampler::new(audio.sample_rate, rate)?;
        let mut samples = resampler.process(&audio.samples)?;
        samples.extend(resampler.finish()?);
        Ok(samples)
    };
    resample().map_err(|e| unusable(&audio_failed(e)))
}

fn audio_failed(error: AudioError) -> CliError {
    match error {
        AudioError::InvalidConfig(why) | AudioError::Resample(why) | AudioError::Device(why) => {
            failed(why)
        }
        other => failed(format!("{other:?}")),
    }
}

/// Creates the output file, unless that would empty one of the recordings.
fn create(path: &Path, inputs: &[PathBuf]) -> Result<File, CliError> {
    let file = identity(path);
    if file.is_some() && inputs.iter().any(|input| identity(input) == file) {
        return Err(CliError::Usage(format!(
            "--out would overwrite {}, which --in reads",
            path.display()
        )));
    }
    File::create(path).map_err(|e| unwritable(path, &e))
}

/// The device and inode of a file, which all its names and links share. `None` if there is none.
#[cfg(unix)]
fn identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let file = fs::metadata(path).ok()?;
    Some((file.dev(), file.ino()))
}

/// The real path of a file, which a hard link does not share. `None` if there is none.
#[cfg(not(unix))]
fn identity(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

fn unwritable(path: &Path, error: &io::Error) -> CliError {
    failed(format!("cannot write {}: {error}", path.display()))
}

/// The input of a [`FakeDevice`] that plays what is sent to it, and silence in between.
fn microphone() -> (Sender<Vec<f32>>, impl FnMut(u64) -> f32 + Send + 'static) {
    let (sender, receiver) = channel::<Vec<f32>>();
    let mut playing = Vec::new().into_iter();
    let input = move |_| {
        playing
            .next()
            .or_else(|| {
                playing = receiver.try_recv().ok()?.into_iter();
                playing.next()
            })
            .unwrap_or(0.0)
    };
    (sender, input)
}

/// What the engine has reported so far.
struct Progress<'a> {
    printer: Printer<'a>,
    written: io::Result<()>,
    /// Since when no turn has been open. `None` while one is.
    idle_since: Option<Instant>,
    /// The recording that plays has got a whole reply.
    replied: bool,
    /// Something failed, took too long or was lost, or a reply was empty.
    trouble: bool,
}

impl<'a> Progress<'a> {
    fn new(printer: Printer<'a>) -> Self {
        Self {
            printer,
            written: Ok(()),
            idle_since: Some(Instant::now()),
            replied: false,
            trouble: false,
        }
    }

    fn follow(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::TurnStarted { .. } => self.idle_since = None,
            EngineEvent::TurnEnded { outcome, .. } => {
                self.idle_since = Some(Instant::now());
                match outcome {
                    TurnOutcome::Completed if self.printer.replying => self.replied = true,
                    TurnOutcome::NoSpeech | TurnOutcome::Stopped => {}
                    _ => self.trouble = true,
                }
            }
            EngineEvent::CaptureLost { .. } | EngineEvent::VadFailed { .. } => self.trouble = true,
            _ => {}
        }
        if self.written.is_ok() {
            self.written = self.printer.print(event);
        }
    }
}

/// What has to pass before the next recording can be heard as a new turn.
struct Pauses {
    /// More than this much silence ends every turn.
    silence: Duration,
    /// The engine does not listen for this long after a reply.
    after_reply: Duration,
}

/// Moves the device on in real time and plays the recordings into it, each once the one before
/// is over. Cancels `stop` at the end, and returns the names of those that got no reply.
async fn feed(
    device: &mut FakeDevice,
    recordings: Vec<(&Path, Vec<f32>)>,
    microphone: Sender<Vec<f32>>,
    pauses: Pauses,
    time_limit: Duration,
    progress: &RefCell<Progress<'_>>,
    stop: &CancelToken,
) -> Result<Vec<String>, CliError> {
    let rate = f64::from(DeviceConfig::default().sample_rate);
    let mut recordings = recordings.into_iter();
    let mut playing: Option<&Path> = None;
    let mut unanswered = Vec::new();
    let started = Instant::now();
    let mut moved = started;
    let mut silent_from = started;
    let mut ticks = interval(TICK);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        let now = Instant::now();
        // The engine has had the audio up to the last step. The next one may be longer than a
        // tick, because a stage that is busy holds up this future too.
        let heard = std::mem::replace(&mut moved, now);
        device.advance(now - heard);
        if stop.is_cancelled() {
            return Ok(unanswered);
        }
        if now - started >= time_limit {
            stop.cancel();
            return Err(failed(format!(
                "stopped: the talk reached its limit of {time_limit:?}"
            )));
        }
        let mut progress = progress.borrow_mut();
        if let Some(path) = playing {
            let listening = progress
                .idle_since
                .is_some_and(|since| now - since >= pauses.after_reply);
            if !listening || heard <= silent_from + pauses.silence {
                continue;
            }
            if !std::mem::take(&mut progress.replied) {
                unanswered.push(path.display().to_string());
            }
        }
        let Some((path, samples)) = recordings.next() else {
            stop.cancel();
            return Ok(unanswered);
        };
        playing = Some(path);
        silent_from = now + Duration::from_secs_f64(samples.len() as f64 / rate);
        _ = microphone.send(samples);
    }
}
