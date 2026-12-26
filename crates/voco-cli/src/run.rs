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
/// The lowest rate of a recording. A much lower one, as in a damaged header, would turn a small
/// file into gigabytes at the rate of the device.
const LOWEST_RATE: u32 = 8_000;

/// The stages that a talk runs over.
#[non_exhaustive]
pub struct Stages {
    /// Speech to text.
    pub stt: Arc<dyn Stt>,
    /// The middle, which decides what the agent says.
    pub mid: Arc<dyn Mid>,
    /// Text to speech.
    pub tts: Arc<dyn Tts>,
    /// What a report says about them, a line each.
    pub(crate) about: Vec<String>,
}

impl Stages {
    /// Puts three stages together.
    pub fn new(stt: Arc<dyn Stt>, mid: Arc<dyn Mid>, tts: Arc<dyn Tts>) -> Self {
        Self {
            stt,
            mid,
            tts,
            about: Vec::new(),
        }
    }
}

pub(crate) fn failed(why: impl Display) -> CliError {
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
/// written, the time limit is reached, a recording gets no reply that is played to its end, a
/// turn fails or gets an empty reply, or audio is lost. A reply that the model stopped at its
/// length limit is no error.
pub async fn talk<V: Vad>(
    options: &TalkOptions,
    stages: Stages,
    vad: V,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    let recordings = options
        .inputs
        .iter()
        .map(|path| Ok((path.display().to_string(), load(path)?)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut rig = Rig::new(stages, vad, options.output.is_some())?;
    // Created before the talk, which would be lost if the file could not be written after it.
    let output = match &options.output {
        None => None,
        Some(path) => Some((path, create(path, &options.inputs)?)),
    };
    let mut printer = Printer::new(out, err);
    let talk = rig
        .converse(recordings, options.time_limit, |event, _| {
            let printed = printer.print(event);
            printed.map_err(|e| failed(format!("cannot write the talk: {e}")))
        })
        .await;
    if let Some((path, mut file)) = output {
        file.write_all(&write_wav(&rig.recorded()))
            .map_err(|e| unwritable(path, &e))?;
    }
    let reception = talk?;
    if reception.late {
        return Err(failed(format!(
            "stopped: the talk reached its limit of {:?}",
            options.time_limit
        )));
    }
    if !reception.unanswered.is_empty() {
        let names = reception.unanswered.join(", ");
        return Err(failed(format!("no reply to {names}")));
    }
    if reception.trouble {
        return Err(failed("a part of the talk went wrong"));
    }
    Ok(())
}

/// Reads a recording and converts it to the rate of the device.
fn load(path: &Path) -> Result<Vec<f32>, CliError> {
    let bytes =
        fs::read(path).map_err(|e| failed(format!("cannot read {}: {e}", path.display())))?;
    let unusable = |why: &dyn Display| {
        failed(format!(
            "cannot use {}: {why}. voco reads mono 16-bit WAV (PCM) and mono 16-bit FLAC",
            path.display()
        ))
    };
    let audio = read_audio(&bytes).map_err(|e| unusable(&e))?;
    resample(&audio).map_err(|e| unusable(&e))
}

/// Converts a recording to the rate of the device.
pub(crate) fn resample(audio: &Audio) -> Result<Vec<f32>, CliError> {
    if audio.sample_rate < LOWEST_RATE {
        return Err(failed(format!(
            "the sample rate of {} Hz is below {LOWEST_RATE} Hz",
            audio.sample_rate
        )));
    }
    let convert = || {
        let mut resampler = Resampler::new(audio.sample_rate, DeviceConfig::default().sample_rate)?;
        let mut samples = resampler.process(&audio.samples)?;
        samples.extend(resampler.finish()?);
        Ok(samples)
    };
    convert().map_err(audio_failed)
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

/// An engine that hears recordings in place of a microphone.
pub(crate) struct Rig<V: Vad> {
    engine: HalfDuplexEngine<V>,
    device: FakeDevice,
    audio: AudioEngine,
    microphone: Sender<Vec<f32>>,
    pauses: Pauses,
}

impl<V: Vad> Rig<V> {
    /// Keeps what is played for [`recorded`](Self::recorded) if `recording` is set.
    pub(crate) fn new(stages: Stages, vad: V, recording: bool) -> Result<Self, CliError> {
        let settings = EngineOptions::default();
        let hold = &settings.hold;
        let pauses = Pauses {
            silence: hold.extended_hold().min(hold.safety_timeout()),
            after_reply: settings.listen_delay,
        };
        let engine = HalfDuplexEngine::new(stages.stt, stages.mid, stages.tts, vad, settings)
            .map_err(failed)?;
        let (microphone, input) = microphone();
        let mut device = FakeDevice::new(DeviceConfig::default()).with_input_fn(input);
        if recording {
            device = device.with_recording();
        }
        let audio =
            AudioEngine::start(&mut device, EngineConfig::default()).map_err(audio_failed)?;
        Ok(Self {
            engine,
            device,
            audio,
            microphone,
            pauses,
        })
    }

    /// Holds one conversation, in which these named recordings are what the user says, for at
    /// most `limit`. `on_event` also gets whether the event ends a turn that had a reply. The
    /// conversation ends early with the first error of `on_event`.
    pub(crate) async fn converse(
        &mut self,
        recordings: Vec<(String, Vec<f32>)>,
        limit: Duration,
        mut on_event: impl FnMut(&EngineEvent, bool) -> Result<(), CliError>,
    ) -> Result<Reception, CliError> {
        let stop = CancelToken::new();
        let progress = RefCell::new(Progress::new());
        let feed = feed(
            &mut self.device,
            recordings,
            &self.microphone,
            &self.pauses,
            limit,
            &progress,
            &stop,
        );
        let conversation = async {
            let mut taken = Ok(());
            let ended = self
                .engine
                .run(&mut self.audio, &stop, |event| {
                    let replied = progress.borrow_mut().follow(&event);
                    if taken.is_ok() {
                        taken = on_event(&event, replied);
                        if taken.is_err() {
                            stop.cancel();
                        }
                    }
                })
                .await;
            stop.cancel();
            taken?;
            ended.map_err(failed)
        };
        let ((), ended) = futures::join!(feed, conversation);
        ended?;
        Ok(progress.into_inner().reception)
    }

    /// Everything that was played.
    pub(crate) fn recorded(&mut self) -> Audio {
        // The device holds back the buffer that is still playing.
        self.device.advance(TICK);
        Audio {
            sample_rate: DeviceConfig::default().sample_rate,
            samples: self.device.output().to_vec(),
        }
    }
}

/// How the recordings of a conversation were received.
#[derive(Default)]
pub(crate) struct Reception {
    /// The names of the recordings that got no reply that was played to its end.
    pub(crate) unanswered: Vec<String>,
    /// Something failed, took too long or was lost, or a reply was empty.
    pub(crate) trouble: bool,
    /// The conversation was stopped at its limit.
    pub(crate) late: bool,
}

/// What the engine has reported so far.
struct Progress {
    /// Since when no turn has been open. `None` while one is.
    idle_since: Option<Instant>,
    /// The open turn has had some of its reply.
    replying: bool,
    /// The recording that plays has got a reply that was played to its end.
    replied: bool,
    reception: Reception,
}

impl Progress {
    fn new() -> Self {
        Self {
            idle_since: Some(Instant::now()),
            replying: false,
            replied: false,
            reception: Reception::default(),
        }
    }

    /// Whether `event` ends a turn that had a reply.
    fn follow(&mut self, event: &EngineEvent) -> bool {
        let mut had_reply = false;
        match event {
            EngineEvent::TurnStarted { .. } => self.idle_since = None,
            EngineEvent::AgentText { .. } => self.replying = true,
            EngineEvent::TurnEnded { outcome, .. } => {
                self.idle_since = Some(Instant::now());
                had_reply = std::mem::take(&mut self.replying);
                match outcome {
                    TurnOutcome::Completed if had_reply => self.replied = true,
                    TurnOutcome::NoSpeech | TurnOutcome::Stopped => {}
                    _ => self.reception.trouble = true,
                }
            }
            EngineEvent::CaptureLost { .. } | EngineEvent::VadFailed { .. } => {
                self.reception.trouble = true;
            }
            _ => {}
        }
        had_reply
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
/// is over. Cancels `stop` at the end.
async fn feed(
    device: &mut FakeDevice,
    recordings: Vec<(String, Vec<f32>)>,
    microphone: &Sender<Vec<f32>>,
    pauses: &Pauses,
    limit: Duration,
    progress: &RefCell<Progress>,
    stop: &CancelToken,
) {
    let rate = f64::from(DeviceConfig::default().sample_rate);
    let mut recordings = recordings.into_iter();
    let mut playing: Option<String> = None;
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
            return;
        }
        let mut progress = progress.borrow_mut();
        if now - started >= limit {
            progress.reception.late = true;
            stop.cancel();
            return;
        }
        if let Some(name) = &playing {
            let listening = progress
                .idle_since
                .is_some_and(|since| now - since >= pauses.after_reply);
            if !listening || heard <= silent_from + pauses.silence {
                continue;
            }
            if !std::mem::take(&mut progress.replied) {
                progress.reception.unanswered.push(name.clone());
            }
        }
        let Some((name, samples)) = recordings.next() else {
            stop.cancel();
            return;
        };
        playing = Some(name);
        silent_from = now + Duration::from_secs_f64(samples.len() as f64 / rate);
        _ = microphone.send(samples);
    }
}
