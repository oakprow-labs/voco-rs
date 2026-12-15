use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::ring::{Ring, lock};
use crate::{AudioDevice, AudioError, InputCallback, OutputCallback, PlaybackBuffer, Resampler};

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
            capture_capacity_frames: 32_000,
        }
    }
}

#[derive(Debug)]
pub struct AudioEngine {
    playback: PlaybackBuffer,
    capture: Arc<Mutex<Ring>>,
    dropped: Arc<AtomicU64>,
}

impl AudioEngine {
    pub fn start(device: &mut impl AudioDevice, config: EngineConfig) -> Result<Self, AudioError> {
        let device_config = device.config();
        if device_config.buffer_frames == 0 {
            return Err(AudioError::InvalidConfig(
                "device buffer must be at least one frame".into(),
            ));
        }
        if config.capture_capacity_frames == 0 {
            return Err(AudioError::InvalidConfig(
                "capture capacity must be at least one frame".into(),
            ));
        }
        let playback = PlaybackBuffer::new(config.playback_capacity_frames)?;
        let mut resampler = Resampler::new(device_config.sample_rate, CAPTURE_SAMPLE_RATE)?;
        let capture = Arc::new(Mutex::new(Ring::new(config.capture_capacity_frames)));
        let dropped = Arc::new(AtomicU64::new(0));

        let speaker = playback.clone();
        let output: OutputCallback = Box::new(move |out| {
            speaker.render_audible(out);
        });

        let queue = Arc::clone(&capture);
        let drops = Arc::clone(&dropped);
        let mut resampled = Vec::with_capacity(device_config.buffer_frames);
        let input: InputCallback = Box::new(move |samples| {
            resampled.clear();
            if resampler.process_into(samples, &mut resampled).is_err() {
                return;
            }
            let accepted = lock(&queue).push(&resampled);
            drops.fetch_add((resampled.len() - accepted) as u64, Ordering::Relaxed);
        });

        device.start(output, input)?;
        Ok(Self {
            playback,
            capture,
            dropped,
        })
    }

    pub fn playback(&self) -> PlaybackBuffer {
        self.playback.clone()
    }

    pub fn read_capture(&mut self, out: &mut [f32]) -> usize {
        lock(&self.capture).pop(out)
    }

    pub fn capture_dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}
