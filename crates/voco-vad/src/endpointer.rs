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
}

impl<V: Vad> Endpointer<V> {
    pub fn new(vad: V, config: EndpointerConfig) -> Result<Self, VadError> {
        let _ = (vad, config);
        Err(VadError::Backend("not implemented".into()))
    }

    pub fn push(&mut self, _frame: &[f32]) -> Result<Option<VadEvent>, VadError> {
        let _ = (&self.vad, &self.config);
        Err(VadError::Backend("not implemented".into()))
    }

    pub fn finish(&mut self) -> Result<Option<VadEvent>, VadError> {
        Err(VadError::Backend("not implemented".into()))
    }

    pub fn is_speaking(&self) -> bool {
        false
    }

    pub fn reset(&mut self) {}
}
