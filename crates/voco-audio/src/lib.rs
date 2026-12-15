//! Audio engine of the voco-rs voice pipeline: device I/O, resampling and the
//! playback buffer with its played-frame counter.

#[cfg(any(feature = "cpal", test))]
mod adapt;
mod device;
mod engine;
mod error;
mod fake;
mod playback;
mod resample;
mod ring;

pub use device::{AudioDevice, DeviceConfig, InputCallback, OutputCallback};
pub use engine::{AudioEngine, CAPTURE_SAMPLE_RATE, EngineConfig};
pub use error::AudioError;
pub use fake::FakeDevice;
pub use playback::PlaybackBuffer;
pub use resample::Resampler;
