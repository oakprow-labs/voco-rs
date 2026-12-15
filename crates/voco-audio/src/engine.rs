use crate::{AudioDevice, AudioError, PlaybackBuffer};

pub const CAPTURE_SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EngineConfig {
    pub playback_capacity_frames: usize,
    pub capture_capacity_frames: usize,
}

impl EngineConfig {
    pub fn with_playback_capacity_frames(mut self, frames: usize) -> Self {
        self.playback_capacity_frames = frames;
        self
    }

    pub fn with_capture_capacity_frames(mut self, frames: usize) -> Self {
        self.capture_capacity_frames = frames;
        self
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            playback_capacity_frames: 48_000,
            capture_capacity_frames: 16_000,
        }
    }
}

#[derive(Debug)]
pub struct AudioEngine {
    _private: (),
}

impl AudioEngine {
    pub fn start(
        _device: &mut impl AudioDevice,
        _config: EngineConfig,
    ) -> Result<Self, AudioError> {
        todo!()
    }

    pub fn playback(&self) -> PlaybackBuffer {
        todo!()
    }

    pub fn read_capture(&mut self, _out: &mut [f32]) -> usize {
        todo!()
    }

    pub fn capture_dropped(&self) -> u64 {
        todo!()
    }
}
