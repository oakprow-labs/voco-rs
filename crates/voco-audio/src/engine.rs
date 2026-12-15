use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ring::Ring;
use crate::{AudioDevice, AudioError, InputCallback, OutputCallback, PlaybackBuffer, Resampler};

pub const CAPTURE_SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EngineConfig {
    pub playback_capacity_frames: usize,
    pub capture_capacity_frames: usize,
    pub far_end_capacity_frames: usize,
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

    pub fn with_far_end_capacity_frames(mut self, frames: usize) -> Self {
        self.far_end_capacity_frames = frames;
        self
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            playback_capacity_frames: 48_000,
            capture_capacity_frames: 32_000,
            far_end_capacity_frames: 32_000,
        }
    }
}

#[derive(Debug)]
pub struct AudioEngine {
    playback: PlaybackBuffer,
    capture: Arc<Ring>,
    dropped: Arc<AtomicU64>,
    far_end: Arc<Ring>,
    far_end_dropped: Arc<AtomicU64>,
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
        if config.far_end_capacity_frames == 0 {
            return Err(AudioError::InvalidConfig(
                "far-end capacity must be at least one frame".into(),
            ));
        }
        let playback = PlaybackBuffer::new(config.playback_capacity_frames)?;
        let mut resampler = Resampler::new(device_config.sample_rate, CAPTURE_SAMPLE_RATE)?;
        let capture = Arc::new(Ring::new(config.capture_capacity_frames));
        let dropped = Arc::new(AtomicU64::new(0));

        let far_end = Arc::new(Ring::new(config.far_end_capacity_frames));
        let far_end_dropped = Arc::new(AtomicU64::new(0));

        let speaker = playback.clone();
        let mut far_resampler = Resampler::new(device_config.sample_rate, CAPTURE_SAMPLE_RATE)?;
        let far_queue = Arc::clone(&far_end);
        let far_drops = Arc::clone(&far_end_dropped);
        let mut sent = Vec::with_capacity(device_config.buffer_frames);
        let mut far_resampled = Vec::with_capacity(device_config.buffer_frames);
        let output: OutputCallback = Box::new(move |out| {
            let audible = speaker.render_audible(out);
            sent.clear();
            sent.extend_from_slice(&out[..audible]);
            sent.resize(out.len(), 0.0);
            far_resampled.clear();
            if far_resampler
                .process_into(&sent, &mut far_resampled)
                .is_err()
            {
                return;
            }
            let accepted = far_queue.push(&far_resampled);
            far_drops.fetch_add((far_resampled.len() - accepted) as u64, Ordering::Relaxed);
        });

        let queue = Arc::clone(&capture);
        let drops = Arc::clone(&dropped);
        let mut resampled = Vec::with_capacity(device_config.buffer_frames);
        let input: InputCallback = Box::new(move |samples| {
            resampled.clear();
            if resampler.process_into(samples, &mut resampled).is_err() {
                return;
            }
            let accepted = queue.push(&resampled);
            drops.fetch_add((resampled.len() - accepted) as u64, Ordering::Relaxed);
        });

        device.start(output, input)?;
        Ok(Self {
            playback,
            capture,
            dropped,
            far_end,
            far_end_dropped,
        })
    }

    pub fn playback(&self) -> PlaybackBuffer {
        self.playback.clone()
    }

    pub fn read_capture(&mut self, out: &mut [f32]) -> usize {
        self.capture.pop(out)
    }

    pub fn capture_dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub fn read_far_end(&mut self, out: &mut [f32]) -> usize {
        self.far_end.pop(out)
    }

    pub fn far_end_dropped(&self) -> u64 {
        self.far_end_dropped.load(Ordering::Relaxed)
    }
}
