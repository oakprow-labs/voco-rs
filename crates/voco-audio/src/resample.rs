use crate::AudioError;

#[derive(Debug)]
pub struct Resampler {
    _private: (),
}

impl Resampler {
    pub fn new(_from_hz: u32, _to_hz: u32) -> Result<Self, AudioError> {
        todo!()
    }

    pub fn process(&mut self, _input: &[f32]) -> Result<Vec<f32>, AudioError> {
        todo!()
    }

    pub fn finish(&mut self) -> Result<Vec<f32>, AudioError> {
        todo!()
    }
}
