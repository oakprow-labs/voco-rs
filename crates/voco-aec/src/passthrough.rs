use crate::{Aec, AecError};

/// An [`Aec`] that cancels nothing: [`process`](Aec::process) copies the
/// capture frame to the output unchanged.
///
/// It still checks frame lengths, so it catches wiring mistakes in tests and
/// stands in for a real backend. [`push_far_end`](Aec::push_far_end) only
/// checks the length, and [`reset`](Aec::reset) does nothing. The `Default` is
/// 16 kHz with 160-sample (10 ms) frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassthroughAec {
    sample_rate: u32,
    frame_len: usize,
}

impl PassthroughAec {
    /// Makes a passthrough canceller for frames of `frame_len` samples at
    /// `sample_rate` hertz.
    ///
    /// Fails with [`AecError::InvalidConfig`] if either is zero.
    pub fn new(sample_rate: u32, frame_len: usize) -> Result<Self, AecError> {
        if sample_rate == 0 || frame_len == 0 {
            return Err(AecError::InvalidConfig(
                "sample rate and frame length must be non-zero".into(),
            ));
        }
        Ok(Self {
            sample_rate,
            frame_len,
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

impl Default for PassthroughAec {
    fn default() -> Self {
        Self {
            sample_rate: 16_000,
            frame_len: 160,
        }
    }
}

impl Aec for PassthroughAec {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frame_len(&self) -> usize {
        self.frame_len
    }

    fn push_far_end(&mut self, frame: &[f32]) -> Result<(), AecError> {
        self.check(frame.len())
    }

    fn process(&mut self, near: &[f32], out: &mut [f32]) -> Result<(), AecError> {
        self.check(near.len())?;
        self.check(out.len())?;
        out.copy_from_slice(near);
        Ok(())
    }

    fn reset(&mut self) {}
}
