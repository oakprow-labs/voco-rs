#![allow(dead_code)]

use std::f32::consts::TAU;
use std::time::Duration;

use voco_vad::{Endpointer, EndpointerConfig, Vad, VadError, VadEvent};

pub const FRAME_MS: u64 = 10;

pub struct RmsVad {
    sample_rate: u32,
    frame_len: usize,
}

impl RmsVad {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            frame_len: (sample_rate as u64 * FRAME_MS / 1000) as usize,
        }
    }
}

impl Vad for RmsVad {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frame_len(&self) -> usize {
        self.frame_len
    }

    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        if frame.len() != self.frame_len {
            return Err(VadError::InvalidFrameLength {
                expected: self.frame_len,
                got: frame.len(),
            });
        }
        let mean_square = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
        Ok((mean_square.sqrt() * 2.0).min(1.0))
    }

    fn reset(&mut self) {}
}

pub fn tone_frame(sample_rate: u32, frame_index: usize, frame_len: usize) -> Vec<f32> {
    (0..frame_len)
        .map(|i| {
            let n = (frame_index * frame_len + i) as f32;
            0.5 * (TAU * 440.0 * n / sample_rate as f32).sin()
        })
        .collect()
}

pub fn noise_frame(seed: u32, frame_len: usize) -> Vec<f32> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..frame_len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) as f32 / (1 << 24) as f32 - 0.5) * 0.02
        })
        .collect()
}

/// `S` is a frame of tone, `.` a frame of silence, `~` a frame of faint noise.
pub fn pattern_frames(pattern: &str, sample_rate: u32) -> Vec<Vec<f32>> {
    let frame_len = (sample_rate as u64 * FRAME_MS / 1000) as usize;
    pattern
        .chars()
        .enumerate()
        .map(|(index, kind)| match kind {
            'S' => tone_frame(sample_rate, index, frame_len),
            '~' => noise_frame(index as u32, frame_len),
            _ => {
                assert!(kind == '.', "unknown pattern character {kind}");
                vec![0.0; frame_len]
            }
        })
        .collect()
}

pub fn config(min_speech_frames: u64, min_silence_frames: u64) -> EndpointerConfig {
    EndpointerConfig::default()
        .with_min_speech(Duration::from_millis(min_speech_frames * FRAME_MS))
        .with_min_silence(Duration::from_millis(min_silence_frames * FRAME_MS))
}

pub fn endpointer(
    sample_rate: u32,
    config: EndpointerConfig,
) -> Result<Endpointer<RmsVad>, VadError> {
    Endpointer::new(RmsVad::new(sample_rate), config)
}

pub fn frames_to_duration(frames: u64) -> Duration {
    Duration::from_millis(frames * FRAME_MS)
}

/// Pushes every frame and returns `(frame index, event)` pairs; events from
/// `finish` carry the index one past the last frame.
pub fn run(
    endpointer: &mut Endpointer<RmsVad>,
    pattern: &str,
    sample_rate: u32,
) -> Result<Vec<(usize, VadEvent)>, VadError> {
    let mut events = Vec::new();
    let frames = pattern_frames(pattern, sample_rate);
    for (index, frame) in frames.iter().enumerate() {
        if let Some(event) = endpointer.push(frame)? {
            events.push((index, event));
        }
    }
    if let Some(event) = endpointer.finish()? {
        events.push((frames.len(), event));
    }
    Ok(events)
}

pub fn started(frames: u64) -> VadEvent {
    VadEvent::SpeechStarted {
        at: frames_to_duration(frames),
    }
}

pub fn stopped(frames: u64) -> VadEvent {
    VadEvent::SpeechStopped {
        at: frames_to_duration(frames),
    }
}
