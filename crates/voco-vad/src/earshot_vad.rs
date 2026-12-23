use crate::{Vad, VadError};

const SAMPLE_RATE: u32 = 16_000;

/// A [`Vad`] backed by the pure-Rust `earshot` detector.
///
/// It works on 16 kHz mono audio, in frames of `earshot::FRAME_SIZE` samples.
pub struct EarshotVad {
    detector: Box<earshot::Detector>,
}

impl EarshotVad {
    /// Creates a detector for the given sample rate.
    ///
    /// # Errors
    ///
    /// Returns [`VadError::UnsupportedSampleRate`] for any rate other than 16 000 Hz.
    pub fn new(sample_rate: u32) -> Result<Self, VadError> {
        if sample_rate != SAMPLE_RATE {
            return Err(VadError::UnsupportedSampleRate(sample_rate));
        }
        Ok(Self {
            detector: earshot::Detector::default_boxed(),
        })
    }
}

impl Vad for EarshotVad {
    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn frame_len(&self) -> usize {
        earshot::FRAME_SIZE
    }

    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        if frame.len() != earshot::FRAME_SIZE {
            return Err(VadError::InvalidFrameLength {
                expected: earshot::FRAME_SIZE,
                got: frame.len(),
            });
        }
        if let Some(index) = frame.iter().position(|sample| !sample.is_finite()) {
            return Err(VadError::NonFiniteSample { index });
        }
        Ok(self.detector.predict(frame).as_f32().clamp(0.0, 1.0))
    }

    fn reset(&mut self) {
        self.detector.reset();
    }
}
