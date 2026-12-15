use std::time::Duration;

use crate::{Audio, Error, Segment};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SynthSpec {
    pub sample_rate: u32,
    pub total: Duration,
    pub speech: Vec<(Duration, Duration)>,
    pub seed: u64,
}

impl SynthSpec {
    pub fn new(sample_rate: u32, total: Duration) -> Self {
        Self {
            sample_rate,
            total,
            speech: Vec::new(),
            seed: 0,
        }
    }

    pub fn with_speech(mut self, start: Duration, end: Duration) -> Self {
        self.speech.push((start, end));
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Synth {
    pub audio: Audio,
    pub segments: Vec<Segment>,
}

pub fn synthesize(_spec: &SynthSpec) -> Result<Synth, Error> {
    Err(Error::NotImplemented)
}
