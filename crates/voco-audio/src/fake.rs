use std::time::Duration;

use crate::{AudioDevice, AudioError, DeviceConfig, InputCallback, OutputCallback};

#[derive(Debug)]
pub struct FakeDevice {
    _private: (),
}

impl FakeDevice {
    pub fn new(_config: DeviceConfig) -> Self {
        todo!()
    }

    pub fn with_input_fn(self, _input: impl FnMut(u64) -> f32 + Send + 'static) -> Self {
        todo!()
    }

    pub fn with_recording(self) -> Self {
        todo!()
    }

    pub fn advance(&mut self, _elapsed: Duration) {
        todo!()
    }

    pub fn now(&self) -> Duration {
        todo!()
    }

    pub fn frames_played(&self) -> u64 {
        todo!()
    }

    pub fn output(&self) -> &[f32] {
        todo!()
    }
}

impl AudioDevice for FakeDevice {
    fn config(&self) -> DeviceConfig {
        todo!()
    }

    fn start(&mut self, _output: OutputCallback, _input: InputCallback) -> Result<(), AudioError> {
        todo!()
    }
}
