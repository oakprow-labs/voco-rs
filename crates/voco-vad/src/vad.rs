use crate::VadError;

pub trait Vad {
    fn sample_rate(&self) -> u32;
    fn frame_len(&self) -> usize;
    fn process(&mut self, frame: &[f32]) -> Result<f32, VadError>;
    fn reset(&mut self);
}
