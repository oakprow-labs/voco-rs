use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::{Aec, AecError};

const MIN_SAMPLE_RATE: u32 = 8_000;
const MAX_SAMPLE_RATE: u32 = 48_000;

/// An [`Aec`] backed by the pure Rust AEC3 echo canceller of the `sonora`
/// crate (a port of WebRTC's).
///
/// Frames are 10 ms long, so [`frame_len`](Aec::frame_len) is the sample rate
/// divided by 100. The canceller finds the delay between the far end and the
/// capture by itself; the caller only feeds each far-end frame before the
/// capture frame it should be subtracted from. Only the echo canceller runs:
/// noise suppression and gain control are off, so a capture with no echo
/// comes back unchanged apart from a high-pass filter below about 100 Hz.
///
/// The canceller adapts over the first seconds of far-end audio; the echo is
/// attenuated fully only after that.
///
/// A far-end or capture frame holding a NaN or infinite sample is refused with
/// [`AecError::Backend`], naming the first such sample, because AEC3 would
/// keep it in its state and spoil later output. The refused frame changes
/// neither the canceller nor `out`, so the stream can go on with the next one.
pub struct SonoraAec {
    apm: AudioProcessing,
    sample_rate: u32,
    frame_len: usize,
    scratch: Vec<f32>,
}

impl SonoraAec {
    /// Makes a canceller for frames of `sample_rate / 100` samples.
    ///
    /// Fails with [`AecError::InvalidConfig`] if `sample_rate` is outside
    /// 8000 to 48000 hertz or is not a multiple of 100.
    pub fn new(sample_rate: u32) -> Result<Self, AecError> {
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate)
            || !sample_rate.is_multiple_of(100)
        {
            return Err(AecError::InvalidConfig(format!(
                "sample rate {sample_rate} is not a multiple of 100 between \
                 {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE}"
            )));
        }
        let frame_len = (sample_rate / 100) as usize;
        Ok(Self {
            apm: build(sample_rate),
            sample_rate,
            frame_len,
            scratch: vec![0.0; frame_len],
        })
    }

    fn check(&self, len: usize) -> Result<(), AecError> {
        if len == self.frame_len {
            Ok(())
        } else {
            Err(AecError::InvalidFrameLength {
                expected: self.frame_len,
                got: len,
            })
        }
    }
}

fn build(sample_rate: u32) -> AudioProcessing {
    let stream = StreamConfig::new(sample_rate, 1);
    AudioProcessing::builder()
        .config(Config {
            echo_canceller: Some(EchoCanceller::default()),
            ..Config::default()
        })
        .capture_config(stream)
        .render_config(stream)
        .build()
}

fn check_finite(frame: &[f32]) -> Result<(), AecError> {
    match frame.iter().position(|v| !v.is_finite()) {
        Some(index) => Err(AecError::Backend(format!("sample {index} is not finite"))),
        None => Ok(()),
    }
}

fn backend(error: sonora::Error) -> AecError {
    AecError::Backend(error.to_string())
}

impl Aec for SonoraAec {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frame_len(&self) -> usize {
        self.frame_len
    }

    fn push_far_end(&mut self, frame: &[f32]) -> Result<(), AecError> {
        self.check(frame.len())?;
        check_finite(frame)?;
        self.apm
            .process_render_f32(&[frame], &mut [&mut self.scratch[..]])
            .map_err(backend)
    }

    fn process(&mut self, near: &[f32], out: &mut [f32]) -> Result<(), AecError> {
        self.check(near.len())?;
        self.check(out.len())?;
        check_finite(near)?;
        self.apm
            .process_capture_f32(&[near], &mut [out])
            .map_err(backend)
    }

    fn reset(&mut self) {
        self.apm = build(self.sample_rate);
    }
}
