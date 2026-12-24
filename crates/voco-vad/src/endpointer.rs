use std::time::Duration;

use crate::{Vad, VadError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
/// A speech boundary reported by an [`Endpointer`].
///
/// Stream time counts from the first frame pushed, or from the last reset, and
/// is exact (samples over sample rate). It is not the time the event was confirmed.
pub enum VadEvent {
    /// Speech began.
    SpeechStarted {
        /// Stream time of the start of the first voiced frame of the run.
        at: Duration,
    },
    /// Speech ended.
    SpeechStopped {
        /// Stream time of the start of the silent run, which is the end of the last voiced frame.
        at: Duration,
    },
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
/// Thresholds and timings for an [`Endpointer`].
///
/// Defaults: threshold 0.5, minimum speech 96 ms, minimum silence 320 ms. Build
/// one from [`Default`] and the `with_*` setters.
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
    /// Sets the score at or above which a frame counts as voiced. [`Endpointer::new`]
    /// rejects a value that is NaN or outside 0.0 to 1.0.
    pub fn with_threshold(mut self, threshold: f32) -> Self {
        self.threshold = threshold;
        self
    }

    /// Sets how much continuous voiced audio is needed before speech is reported to have started.
    pub fn with_min_speech(mut self, min_speech: Duration) -> Self {
        self.min_speech = min_speech;
        self
    }

    /// Sets how much continuous silence is needed before speech is reported to have stopped.
    pub fn with_min_silence(mut self, min_silence: Duration) -> Self {
        self.min_silence = min_silence;
        self
    }

    /// The score at or above which a frame counts as voiced.
    pub fn threshold(&self) -> f32 {
        self.threshold
    }

    /// The continuous voiced time needed to report a start.
    pub fn min_speech(&self) -> Duration {
        self.min_speech
    }

    /// The continuous silent time needed to report a stop.
    pub fn min_silence(&self) -> Duration {
        self.min_silence
    }
}

#[derive(Debug)]
/// Turns a stream of VAD scores into [`VadEvent`]s.
///
/// A frame is voiced when its score is `>=` the threshold. The endpointer
/// reports a start after the minimum speech time of voiced frames and a stop
/// after the minimum silence time of silent frames, rounding each up to whole
/// frames (at least one).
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
    /// Wraps `vad` with the given configuration.
    ///
    /// # Errors
    ///
    /// Returns [`VadError::InvalidConfig`] when the threshold is NaN or outside
    /// 0.0 to 1.0, or when the backend reports a zero sample rate or frame length.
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

    /// Feeds one frame and returns the event it completes, if any.
    ///
    /// # Errors
    ///
    /// Returns the backend's error, such as [`VadError::InvalidFrameLength`] or [`VadError::NonFiniteSample`], and
    /// the frame is not counted.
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

    /// Ends the stream and resets the endpointer.
    ///
    /// Returns a [`VadEvent::SpeechStopped`] when speech is still open, stamped at the
    /// end of the last voiced frame; a start run still pending is dropped.
    ///
    /// # Errors
    ///
    /// Does not fail at present; the `Result` leaves room for backends that can.
    pub fn finish(&mut self) -> Result<Option<VadEvent>, VadError> {
        let event = self.speaking.then(|| VadEvent::SpeechStopped {
            at: self.time_of(self.frames - self.silent_run),
        });
        self.reset();
        Ok(event)
    }

    /// Whether a start has been reported without a matching stop.
    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    /// How long the silence has lasted that may still turn out to be the end of the speech, so
    /// the speech has gone on at least until that long ago. Zero right after a voiced frame, and
    /// while no speech is open.
    pub fn pending_silence(&self) -> Duration {
        self.time_of(self.silent_run)
    }

    /// Clears the backend and all counters, and restarts stream time at zero.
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
