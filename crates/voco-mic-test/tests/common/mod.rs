#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{env, fs, io, process};

use futures::StreamExt;
use futures::executor::block_on;
use futures::stream::{self, BoxStream};
use voco_audio::{AudioDevice, AudioError, DeviceConfig, FakeDevice, InputCallback};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Stt, SttEvent, TurnId,
};
use voco_mic_test::{Format, LINES, Microphones, Model, SaveFolder, run};

/// A steady tone. Its level in dB is that of `amplitude`, less 3 dB.
pub fn tone(rate: u32, seconds: f32, amplitude: f32) -> Vec<f32> {
    let step = std::f32::consts::TAU * 200.0 / rate as f32;
    (0..(rate as f32 * seconds).round() as usize)
        .map(|n| amplitude * (n as f32 * step).sin())
        .collect()
}

/// A spoken line, as far as the checks can tell: a loud middle with a quiet room around it.
pub fn spoken(rate: u32) -> Vec<f32> {
    let room = tone(rate, 0.5, 0.001);
    [&room[..], &tone(rate, 1.0, 0.2), &room].concat()
}

/// What a microphone delivers after a start.
#[derive(Clone, Copy)]
pub enum Delivers {
    Room,
    Zeros,
    Nothing,
    /// The start itself fails.
    Failure,
}

/// Microphones on a virtual clock. They hear what [`Studio::reader`] says and a quiet room.
#[derive(Clone)]
pub struct Studio(Arc<Mutex<Inner>>);

struct Inner {
    microphones: Vec<(&'static str, u32)>,
    channels: usize,
    device: Option<FakeDevice>,
    air: Arc<Mutex<VecDeque<f32>>>,
    deliveries: VecDeque<Delivers>,
    opened: Vec<String>,
    /// The prompt that is being answered, counted from 0.
    prompt: usize,
    unplugged: (&'static str, Range<usize>),
    unlisted: Range<usize>,
}

impl Studio {
    pub fn new(microphones: &[(&'static str, u32)]) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            microphones: microphones.to_vec(),
            channels: 1,
            device: None,
            air: Arc::default(),
            deliveries: VecDeque::new(),
            opened: Vec::new(),
            prompt: 0,
            unplugged: ("", 0..0),
            unlisted: 0..0,
        })))
    }

    pub fn with_channels(self, channels: usize) -> Self {
        self.0.lock().unwrap().channels = channels;
        self
    }

    /// What the next starts deliver. Later ones deliver the room.
    pub fn delivering(self, deliveries: &[Delivers]) -> Self {
        self.0.lock().unwrap().deliveries = deliveries.iter().copied().collect();
        self
    }

    /// Unplugs a microphone when the first of these prompts is answered, and connects it again
    /// when the first after them is.
    pub fn unplugged(self, name: &'static str, prompts: Range<usize>) -> Self {
        self.0.lock().unwrap().unplugged = (name, prompts);
        self
    }

    /// Makes the list of microphones fail from the first of these prompts until after the last.
    pub fn unlisted(self, prompts: Range<usize>) -> Self {
        self.0.lock().unwrap().unlisted = prompts;
        self
    }

    /// The names of the microphones opened so far.
    pub fn opened(&self) -> Vec<String> {
        self.0.lock().unwrap().opened.clone()
    }

    fn pass(&self, time: Duration) {
        if let Some(device) = &mut self.0.lock().unwrap().device {
            device.advance(time);
        }
    }

    /// Someone who, at each prompt in turn, makes a sound and then types the text and Enter.
    /// After the last step the keyboard is closed.
    pub fn reader(&self, steps: Vec<Step>) -> impl FnMut() -> io::Result<Option<String>> {
        let studio = self.clone();
        let mut steps = steps.into_iter().enumerate();
        move || {
            let Some((prompt, (says, types))) = steps.next() else {
                return Ok(None);
            };
            studio.0.lock().unwrap().at(prompt);
            let rate = studio.0.lock().unwrap().rate();
            let sound = says.map(|says| says(rate)).unwrap_or_default();
            let time = Duration::from_secs_f64(sound.len() as f64 / f64::from(rate));
            let air = Arc::clone(&studio.0.lock().unwrap().air);
            *air.lock().unwrap() = sound.into();
            studio.pass(time);
            Ok(Some(types.into()))
        }
    }
}

impl Inner {
    fn rate(&self) -> u32 {
        self.device
            .as_ref()
            .map_or(48_000, |d| d.config().sample_rate)
    }

    fn at(&mut self, prompt: usize) {
        self.prompt = prompt;
        if self.opened.last().is_some_and(|name| !self.has(name)) {
            self.device = None;
        }
    }

    fn has(&self, name: &str) -> bool {
        let (unplugged, prompts) = &self.unplugged;
        name != *unplugged || !prompts.contains(&self.prompt)
    }
}

impl Microphones for Studio {
    fn names(&mut self) -> Result<Vec<String>, AudioError> {
        let inner = self.0.lock().unwrap();
        if inner.unlisted.contains(&inner.prompt) {
            return Err(AudioError::Device("the list is out of order".into()));
        }
        let names = inner.microphones.iter().map(|m| m.0);
        Ok(names.filter(|m| inner.has(m)).map(String::from).collect())
    }

    fn open(&mut self, name: &str) -> Result<Format, AudioError> {
        let mut inner = self.0.lock().unwrap();
        let found = inner.microphones.iter().find(|m| m.0 == name);
        let (_, rate) = *found
            .filter(|m| inner.has(m.0))
            .ok_or_else(|| AudioError::Device(format!("no microphone named {name}")))?;
        inner.opened.push(name.into());
        inner.device = Some(FakeDevice::new(DeviceConfig::new(
            rate,
            rate as usize / 100,
        )));
        Ok(Format::new(rate, inner.channels))
    }

    fn start(&mut self, sink: InputCallback) -> Result<(), AudioError> {
        let mut inner = self.0.lock().unwrap();
        let air = Arc::clone(&inner.air);
        let sample: Box<dyn FnMut(u64) -> f32 + Send> =
            match inner.deliveries.pop_front().unwrap_or(Delivers::Room) {
                Delivers::Room => {
                    Box::new(move |_| air.lock().unwrap().pop_front().unwrap_or(0.0005))
                }
                Delivers::Zeros => Box::new(|_| 0.0),
                Delivers::Nothing => return Ok(()),
                Delivers::Failure => return Err(AudioError::Device("in use".into())),
            };
        let mut device = inner.device.take().unwrap().with_input_fn(sample);
        device.start(Box::new(|_| {}), sink)?;
        inner.device = Some(device);
        Ok(())
    }

    fn wait(&mut self, time: Duration) {
        self.pass(time);
    }
}

pub type Step = (Option<fn(u32) -> Vec<f32>>, &'static str);

/// Presses Enter without a word.
pub const ENTER: Step = (None, "");
/// Reads a line well, then presses Enter.
pub const READ: Step = (Some(spoken), "");
/// The three prompts of one line: start, stop, go on.
pub const LINE: [Step; 3] = [ENTER, READ, ENTER];

/// Everything up to the first line: the microphone, the sound check, a quiet room.
pub const BEGIN: [Step; 5] = [ENTER, ENTER, READ, ENTER, ENTER];

/// A stage that gives the next of its texts whatever it hears, and notes the audio. A `|` splits
/// a text into several finals.
pub struct FakeStt {
    texts: Mutex<VecDeque<Result<String, Error>>>,
    rates: Vec<u32>,
    pub got: Mutex<Vec<(u32, usize)>>,
}

impl FakeStt {
    pub fn new(texts: impl IntoIterator<Item = Result<String, Error>>) -> Self {
        Self {
            texts: Mutex::new(texts.into_iter().collect()),
            rates: vec![16_000],
            got: Mutex::default(),
        }
    }

    /// Accepts these rates in place of 16 kHz.
    pub fn with_rates(mut self, rates: &[u32]) -> Self {
        self.rates = rates.to_vec();
        self
    }

    /// Hears every line right for `rounds` rounds.
    pub fn perfect(rounds: usize) -> Self {
        Self::new(LINES.repeat(rounds).into_iter().map(|line| Ok(line.into())))
    }
}

impl Stt for FakeStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(self.rates.clone())
    }

    fn run(&self, audio: BoxStream<'static, AudioFrame>, _: CancelToken) -> EventStream<SttEvent> {
        let frames: Vec<_> = block_on(audio.collect());
        let samples = frames.iter().map(|f| f.samples.len()).sum();
        self.got
            .lock()
            .unwrap()
            .push((frames[0].sample_rate, samples));
        let text = self.texts.lock().unwrap().pop_front().expect("a text");
        let finals = match text {
            Ok(text) => text.split('|').map(|text| Ok(text.into())).collect(),
            Err(error) => vec![Err(error)],
        };
        let events = (0..).zip(finals).map(|(seq, text)| {
            let (start_ms, end_ms) = (0, 0);
            let to_final = |text| SttEvent::Final {
                text,
                start_ms,
                end_ms,
            };
            text.map(|text| Event::new(TurnId(0), seq, to_final(text)))
        });
        stream::iter(events.collect::<Vec<_>>()).boxed()
    }
}

/// Runs the whole test and returns how it ended and all it printed.
pub fn run_test(studio: &Studio, stt: &FakeStt, steps: Vec<Step>) -> (Result<(), String>, String) {
    run_and_save(studio, stt, None, steps)
}

/// The same, and saves the recordings if there is a folder for them.
pub fn run_and_save(
    studio: &Studio,
    stt: &FakeStt,
    save_to: Option<&SaveFolder>,
    steps: Vec<Step>,
) -> (Result<(), String>, String) {
    let model = Model::new(stt, "a fake model", "The fake model is never wrong.");
    let mut out = Vec::new();
    let ended = run(
        &mut studio.clone(),
        &model,
        save_to,
        &mut studio.reader(steps),
        &mut out,
    );
    (ended, String::from_utf8(out).unwrap())
}

/// The part of the output that is meant to be pasted.
pub fn summary(printed: &str) -> &str {
    let (_, rest) = printed.split_once("--- copy from here ---").unwrap();
    rest.split_once("--- to here ---").unwrap().0
}

/// The steps of a full test that goes well.
pub fn all() -> Vec<Step> {
    let round = LINE.repeat(LINES.len());
    [&BEGIN[..], &round, &[ENTER], &round].concat()
}

/// An empty folder outside of every git work tree, which is deleted after the test.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("voco-mic-test-{}-{number}", process::id());
        let path = env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// The names of the files in one of its folders, in order.
    pub fn files(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.0.join(folder)).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
