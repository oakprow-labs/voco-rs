use std::time::Duration;

use crate::{Vad, VadError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VadEvent {
    SpeechStarted { at: Duration },
    SpeechStopped { at: Duration },
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EndpointerConfig {
    threshold: f32,
    min_speech: Duration,
    min_silence: Duration,
}

impl Default for EndpointerConfig {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            min_speech: Duration::from_millis(96),
            min_silence: Duration::from_millis(320),
        }
    }
}

impl EndpointerConfig {
    pub fn with_threshold(mut self, threshold: f32) -> Self {
        self.threshold = threshold;
        self
    }

    pub fn with_min_speech(mut self, min_speech: Duration) -> Self {
        self.min_speech = min_speech;
        self
    }

    pub fn with_min_silence(mut self, min_silence: Duration) -> Self {
        self.min_silence = min_silence;
        self
    }

    pub fn threshold(&self) -> f32 {
        self.threshold
    }

    pub fn min_speech(&self) -> Duration {
        self.min_speech
    }

    pub fn min_silence(&self) -> Duration {
        self.min_silence
    }
}

#[derive(Debug)]
pub struct Endpointer<V: Vad> {
    vad: V,
    config: EndpointerConfig,
    start_frames: u64,
    stop_frames: u64,
    frames: u64,
    voiced_run: u64,
    silent_run: u64,
    speaking: bool,
}

impl<V: Vad> Endpointer<V> {
    pub fn new(vad: V, config: EndpointerConfig) -> Result<Self, VadError> {
        let threshold = config.threshold;
        if !(0.0..=1.0).contains(&threshold) {
            return Err(VadError::InvalidConfig(format!(
                "threshold {threshold} is outside 0.0 to 1.0"
            )));
        }
        if vad.sample_rate() == 0 || vad.frame_len() == 0 {
            return Err(VadError::InvalidConfig(
                "sample rate and frame length must be non-zero".into(),
            ));
        }
        let start_frames = frames_needed(config.min_speech, &vad);
        let stop_frames = frames_needed(config.min_silence, &vad);
        Ok(Self {
            vad,
            config,
            start_frames,
            stop_frames,
            frames: 0,
            voiced_run: 0,
            silent_run: 0,
            speaking: false,
        })
    }

    pub fn push(&mut self, frame: &[f32]) -> Result<Option<VadEvent>, VadError> {
        let voiced = self.vad.process(frame)? >= self.config.threshold;
        self.frames += 1;
        let event = if voiced {
            self.silent_run = 0;
            if self.speaking {
                None
            } else {
                self.voiced_run += 1;
                (self.voiced_run >= self.start_frames).then(|| {
                    self.speaking = true;
                    VadEvent::SpeechStarted {
                        at: self.time_of(self.frames - self.voiced_run),
                    }
                })
            }
        } else {
            self.voiced_run = 0;
            if self.speaking {
                self.silent_run += 1;
                (self.silent_run >= self.stop_frames).then(|| {
                    self.speaking = false;
                    VadEvent::SpeechStopped {
                        at: self.time_of(self.frames - self.silent_run),
                    }
                })
            } else {
                None
            }
        };
        if event.is_some() {
            self.voiced_run = 0;
            self.silent_run = 0;
        }
        Ok(event)
    }

    pub fn finish(&mut self) -> Result<Option<VadEvent>, VadError> {
        let event = self.speaking.then(|| VadEvent::SpeechStopped {
            at: self.time_of(self.frames - self.silent_run),
        });
        self.reset();
        Ok(event)
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    pub fn reset(&mut self) {
        self.vad.reset();
        self.frames = 0;
        self.voiced_run = 0;
        self.silent_run = 0;
        self.speaking = false;
    }

    fn time_of(&self, frames: u64) -> Duration {
        let samples = frames * self.vad.frame_len() as u64;
        let rate = u64::from(self.vad.sample_rate());
        let nanos = (samples % rate) * 1_000_000_000 / rate;
        Duration::new(samples / rate, nanos as u32)
    }
}

fn frames_needed<V: Vad>(duration: Duration, vad: &V) -> u64 {
    let frame_nanos = vad.frame_len() as u128 * 1_000_000_000;
    let scaled = duration.as_nanos() * u128::from(vad.sample_rate());
    let frames = scaled.div_ceil(frame_nanos);
    u64::try_from(frames).unwrap_or(u64::MAX).max(1)
}
