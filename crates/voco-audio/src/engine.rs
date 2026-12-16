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
        let chunk = device_config.buffer_frames;
        let capture = Arc::new(Ring::new(config.capture_capacity_frames));
        let dropped = Arc::new(AtomicU64::new(0));
        let mut capture_stage = ResampleToQueue::new(
            device_config.sample_rate,
            chunk,
            Arc::clone(&capture),
            Arc::clone(&dropped),
        )?;

        let far_end = Arc::new(Ring::new(config.far_end_capacity_frames));
        let far_end_dropped = Arc::new(AtomicU64::new(0));
        let mut far_stage = ResampleToQueue::new(
            device_config.sample_rate,
            chunk,
            Arc::clone(&far_end),
            Arc::clone(&far_end_dropped),
        )?;

        let speaker = playback.clone();
        let mut sent = Vec::with_capacity(chunk);
        let output: OutputCallback = Box::new(move |out| {
            let audible = speaker.render_audible(out);
            for (start, piece) in (0..).step_by(chunk).zip(out.chunks(chunk)) {
                let heard = audible.saturating_sub(start).min(piece.len());
                sent.clear();
                sent.extend_from_slice(&piece[..heard]);
                sent.resize(piece.len(), 0.0);
                if far_stage.push(&sent).is_err() {
                    return;
                }
            }
        });

        let input: InputCallback = Box::new(move |samples| {
            for piece in samples.chunks(chunk) {
                if capture_stage.push(piece).is_err() {
                    return;
                }
            }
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

/// Resamples device audio to [`CAPTURE_SAMPLE_RATE`] into a bounded queue,
/// with every buffer reserved up front for inputs of at most `max_input`
/// samples, so that `push` never allocates.
struct ResampleToQueue {
    resampler: Resampler,
    resampled: Vec<f32>,
    queue: Arc<Ring>,
    dropped: Arc<AtomicU64>,
}

impl ResampleToQueue {
    fn new(
        from_hz: u32,
        max_input: usize,
        queue: Arc<Ring>,
        dropped: Arc<AtomicU64>,
    ) -> Result<Self, AudioError> {
        let mut resampler = Resampler::new(from_hz, CAPTURE_SAMPLE_RATE)?;
        let resampled = Vec::with_capacity(resampler.reserve(max_input));
        Ok(Self {
            resampler,
            resampled,
            queue,
            dropped,
        })
    }

    fn push(&mut self, input: &[f32]) -> Result<(), AudioError> {
        self.resampled.clear();
        self.resampler.process_into(input, &mut self.resampled)?;
        let accepted = self.queue.push(&self.resampled);
        self.dropped
            .fetch_add((self.resampled.len() - accepted) as u64, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queue_stage_buffer_never_grows_for_chunks_up_to_its_size() -> Result<(), AudioError> {
        for rate in [8_000, 11_025, 16_000, 44_100, 48_000, 192_000] {
            for max in [1, 7, 48, 480] {
                let queue = Arc::new(Ring::new(1));
                let mut stage =
                    ResampleToQueue::new(rate, max, queue, Arc::new(AtomicU64::new(0)))?;
                let before = (stage.resampled.as_ptr(), stage.resampled.capacity());
                let input: Vec<f32> = (0..max).map(|i| (i as f32 * 0.37).sin()).collect();
                for n in [0, 1, max, max, max.saturating_sub(1), 1, max] {
                    stage.push(&input[..n])?;
                    let after = (stage.resampled.as_ptr(), stage.resampled.capacity());
                    assert_eq!(after, before, "rate {rate}, max {max}, input {n}");
                }
            }
        }
        Ok(())
    }
}
