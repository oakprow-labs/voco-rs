use crate::AecError;

pub trait Aec {
    fn sample_rate(&self) -> u32;
    fn frame_len(&self) -> usize;
    fn push_far_end(&mut self, frame: &[f32]) -> Result<(), AecError>;
    fn process(&mut self, near: &[f32], out: &mut [f32]) -> Result<(), AecError>;
    fn reset(&mut self);
}
