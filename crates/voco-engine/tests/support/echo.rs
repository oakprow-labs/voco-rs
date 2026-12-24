//! A room where the microphone hears the speaker, and an echo canceller that logs its calls.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::future::join;
use tokio::time::sleep;
use voco_aec::{Aec, AecError};
use voco_audio::{
    AudioDevice, AudioEngine, AudioError, DeviceConfig, EngineConfig, FakeDevice, InputCallback,
    OutputCallback,
};
use voco_core::CancelToken;
use voco_engine::{EngineEvent, FullDuplexEngine};

use super::*;

/// The microphone hears what the speaker plays in the same period, `echo` times as loud.
pub struct Room<'a> {
    pub device: &'a mut FakeDevice,
    pub echo: f32,
}

impl AudioDevice for Room<'_> {
    fn config(&self) -> DeviceConfig {
        self.device.config()
    }
    fn start(
        &mut self,
        mut output: OutputCallback,
        mut input: InputCallback,
    ) -> Result<(), AudioError> {
        let echo = self.echo;
        let played = Arc::new(Mutex::new(Vec::new()));
        let speaker = Arc::clone(&played);
        self.device.start(
            Box::new(move |out| {
                output(out);
                *speaker.lock().unwrap() = out.to_vec();
            }),
            Box::new(move |captured| {
                let played = played.lock().unwrap();
                // What the engine left unwritten is a NaN here and silence in the room.
                let mix = captured.iter().zip(&*played).map(|(sample, played)| {
                    let played = if played.is_nan() { 0.0 } else { *played };
                    sample + echo * played
                });
                input(&mix.collect::<Vec<_>>());
            }),
        )
    }
}

/// A device whose speaker and microphone run only when told, each for some periods of 10 ms.
#[derive(Default)]
struct ByHand(Arc<Mutex<Option<(OutputCallback, InputCallback)>>>);

impl ByHand {
    fn run(&self, played: usize, captured: usize) {
        if let Some((output, input)) = self.0.lock().unwrap().as_mut() {
            (0..played).for_each(|_| output(&mut [0.0; FRAME]));
            (0..captured).for_each(|_| input(&[0.0; FRAME]));
        }
    }
}

impl AudioDevice for ByHand {
    fn config(&self) -> DeviceConfig {
        DeviceConfig::new(RATE, FRAME)
    }
    fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError> {
        *self.0.lock().unwrap() = Some((output, input));
        Ok(())
    }
}

/// A full-duplex engine that has nothing to say.
pub fn cleaning(aec: FakeAec) -> FullDuplexEngine<LoudVad, FakeAec> {
    let (stt, mid, tts) = (answering_stt("hi"), quiet_mid(), speaking_tts());
    FullDuplexEngine::new(stt, mid, tts, LoudVad, aec, options()).unwrap()
}

/// One run of `engine` on a silent device that every 10 ms plays and captures so many periods.
pub async fn run_by_hand(
    engine: &mut FullDuplexEngine<LoudVad, FakeAec>,
    queues: EngineConfig,
    periods: &[(usize, usize)],
) -> Vec<EngineEvent> {
    let mut device = ByHand::default();
    let mut audio = AudioEngine::start(&mut device, queues).unwrap();
    let stop = CancelToken::new();
    let world = async {
        sleep(ms(5)).await;
        for &(played, captured) in periods {
            device.run(played, captured);
            sleep(ms(10)).await;
        }
        stop.cancel();
    };
    let mut events = Vec::new();
    let run = engine.run(&mut audio, &stop, |event| events.push(event));
    join(run, world).await.0.unwrap();
    events
}

/// What a [`FakeAec`] was asked to do and what it gave back.
#[derive(Clone, Default)]
pub struct AecLog {
    calls: Arc<Mutex<String>>,
    cleaned: Arc<Mutex<Vec<f32>>>,
}

impl AecLog {
    /// `r` for a reset, `f` for a far-end frame, `c` for a captured one and `x` for a refused one.
    pub fn calls(&self) -> String {
        self.calls.lock().unwrap().clone()
    }
    pub fn cleaned(&self) -> Vec<f32> {
        self.cleaned.lock().unwrap().clone()
    }
    fn call(&self, kind: char) {
        self.calls.lock().unwrap().push(kind);
    }
}

/// Maps a far-end sample and the captured one to the clean one.
pub type Clean = fn(f32, f32) -> f32;

/// Takes the n-th far-end frame since its reset for what the speaker played during the n-th
/// captured one, and makes each sample out of the two. It refuses a NaN.
pub struct FakeAec {
    sample_rate: u32,
    frame_len: usize,
    clean: Clean,
    far_end: VecDeque<Vec<f32>>,
    log: AecLog,
}

impl FakeAec {
    pub fn new(clean: Clean) -> (Self, AecLog) {
        let log = AecLog::default();
        let aec = Self {
            sample_rate: RATE,
            frame_len: FRAME,
            clean,
            far_end: VecDeque::new(),
            log: log.clone(),
        };
        (aec, log)
    }

    pub fn with_frames(mut self, sample_rate: u32, frame_len: usize) -> Self {
        self.sample_rate = sample_rate;
        self.frame_len = frame_len;
        self
    }

    fn check(&self, frame: &[f32]) -> Result<(), AecError> {
        if frame.len() != self.frame_len {
            return Err(AecError::InvalidFrameLength {
                expected: self.frame_len,
                got: frame.len(),
            });
        }
        if frame.iter().any(|sample| sample.is_nan()) {
            self.log.call('x');
            return Err(AecError::Backend("not a number".into()));
        }
        Ok(())
    }
}

impl Aec for FakeAec {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn frame_len(&self) -> usize {
        self.frame_len
    }
    fn push_far_end(&mut self, frame: &[f32]) -> Result<(), AecError> {
        self.check(frame)?;
        self.log.call('f');
        self.far_end.push_back(frame.to_vec());
        Ok(())
    }
    fn process(&mut self, near: &[f32], out: &mut [f32]) -> Result<(), AecError> {
        self.check(near)?;
        let Some(far_end) = self.far_end.pop_front() else {
            return Err(AecError::Backend("captured before its far end".into()));
        };
        self.log.call('c');
        for ((out, far), near) in out.iter_mut().zip(far_end).zip(near) {
            *out = (self.clean)(far, *near);
        }
        self.log.cleaned.lock().unwrap().extend_from_slice(out);
        Ok(())
    }
    fn reset(&mut self) {
        self.log.call('r');
        self.far_end.clear();
    }
}
