use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ring::Ring;
use crate::{AudioDevice, AudioError, InputCallback, OutputCallback, PlaybackBuffer, Resampler};

/// Sample rate of the capture and far-end queues in Hz: 16 kHz mono, whatever the device rate.
pub const CAPTURE_SAMPLE_RATE: u32 = 16_000;

/// Queue sizes of an [`AudioEngine`], in frames at [`CAPTURE_SAMPLE_RATE`]. `Default` holds 48000 playback frames and 32000 capture and far-end frames.
///
/// The struct is `#[non_exhaustive]`; use `Default` and the `with_*` setters. A capacity of 0 is refused by [`AudioEngine::start`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EngineConfig {
    /// Capacity of the [`PlaybackBuffer`], in frames at the rate the caller pushes.
    pub playback_capacity_frames: usize,
    /// Capacity of the capture queue, in frames at [`CAPTURE_SAMPLE_RATE`]. When it is full, new capture frames are dropped and counted.
    pub capture_capacity_frames: usize,
    /// Capacity of the far-end queue, in frames at [`CAPTURE_SAMPLE_RATE`]. When it is full, new far-end frames are dropped and counted.
    pub far_end_capacity_frames: usize,
}

impl EngineConfig {
    /// Returns the config with `playback_capacity_frames` replaced.
    pub fn with_playback_capacity_frames(mut self, frames: usize) -> Self {
        self.playback_capacity_frames = frames;
        self
    }

    /// Returns the config with `capture_capacity_frames` replaced.
    pub fn with_capture_capacity_frames(mut self, frames: usize) -> Self {
        self.capture_capacity_frames = frames;
        self
    }

    /// Returns the config with `far_end_capacity_frames` replaced.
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

/// The audio side of a pipeline: a playback buffer feeding the device's output, and two bounded queues at [`CAPTURE_SAMPLE_RATE`], one with what the microphone captured and one with the exact audio handed to the speaker (the far-end reference for echo cancellation).
///
/// Neither queue ever blocks the device callbacks: when one is full the new frames are dropped and counted.
#[derive(Debug)]
pub struct AudioEngine {
    playback: PlaybackBuffer,
    playback_sample_rate: u32,
    capture: Arc<Ring>,
    dropped: Arc<AtomicU64>,
    far_end: Arc<Ring>,
    far_end_dropped: Arc<AtomicU64>,
}

impl AudioEngine {
    /// Starts `device` with callbacks wired to a new engine.
    ///
    /// The output callback renders the [`PlaybackBuffer`] into the speaker buffer and copies what was sent to the speaker, silence for padding and pause, into the far-end queue. The input callback resamples captured audio into the capture queue. Both split their buffers into chunks of at most the device's `buffer_frames`, so they reuse the memory reserved here whatever size the driver delivers.
    ///
    /// Fails with [`AudioError::InvalidConfig`] when the device buffer or the capture or far-end capacity is zero, when the playback capacity is zero, or when the device rate cannot be resampled to [`CAPTURE_SAMPLE_RATE`]; any error from `device.start` is passed on.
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
            playback_sample_rate: device_config.sample_rate,
            capture,
            dropped,
            far_end,
            far_end_dropped,
        })
    }

    /// Returns a handle to the playback buffer. Clones share one buffer, so the caller feeds, pauses and flushes it from any thread.
    pub fn playback(&self) -> PlaybackBuffer {
        self.playback.clone()
    }

    /// Returns the device's rate in Hz, which audio pushed to the [`PlaybackBuffer`] must have.
    pub fn playback_sample_rate(&self) -> u32 {
        self.playback_sample_rate
    }

    /// Moves up to `out.len()` captured samples, already at [`CAPTURE_SAMPLE_RATE`], from the capture queue into `out`, and returns how many it wrote. It never blocks: 0 means nothing is queued.
    pub fn read_capture(&mut self, out: &mut [f32]) -> usize {
        self.capture.pop(out)
    }

    /// Number of capture samples dropped so far because the capture queue was full.
    pub fn capture_dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Moves up to `out.len()` far-end samples, at [`CAPTURE_SAMPLE_RATE`], into `out`, and returns how many it wrote. The far end is what the output callback handed the speaker, with zeros for padding and for pauses. It never blocks.
    pub fn read_far_end(&mut self, out: &mut [f32]) -> usize {
        self.far_end.pop(out)
    }

    /// Number of far-end samples dropped so far because the far-end queue was full.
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
