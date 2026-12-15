use crate::AudioError;

pub type OutputCallback = Box<dyn FnMut(&mut [f32]) + Send>;
pub type InputCallback = Box<dyn FnMut(&[f32]) + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeviceConfig {
    pub sample_rate: u32,
    pub buffer_frames: usize,
}

impl DeviceConfig {
    pub fn new(sample_rate: u32, buffer_frames: usize) -> Self {
        Self {
            sample_rate,
            buffer_frames,
        }
    }

    pub fn with_sample_rate(mut self, sample_rate: u32) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    pub fn with_buffer_frames(mut self, buffer_frames: usize) -> Self {
        self.buffer_frames = buffer_frames;
        self
    }
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self::new(48_000, 480)
    }
}

pub trait AudioDevice {
    fn config(&self) -> DeviceConfig;
    fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError>;
}
