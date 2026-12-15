use crate::{Vad, VadError};

pub struct EarshotVad {
    sample_rate: u32,
    detector: Option<earshot::Detector>,
}

impl EarshotVad {
    pub fn new(_sample_rate: u32) -> Result<Self, VadError> {
        Err(VadError::Backend("not implemented".into()))
    }
}

impl Vad for EarshotVad {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frame_len(&self) -> usize {
        usize::from(self.detector.is_some())
    }

    fn process(&mut self, _frame: &[f32]) -> Result<f32, VadError> {
        Err(VadError::Backend("not implemented".into()))
    }

    fn reset(&mut self) {}
}
