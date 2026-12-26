//! Audio engine of the voco-rs voice pipeline: device I/O, resampling and the
//! playback buffer with its played-frame counter.
//!
//! The real-device backends, `CpalDevice` and `CpalInput` (a microphone alone),
//! sit behind the `cpal` feature, which is off by default. They are experimental,
//! not yet validated on hardware: the M3 loopback check on real devices is
//! deferred to a validation day (see `docs/manual-validation.md`). The fake device
//! carries the automated checks.

#[cfg(any(feature = "cpal", test))]
mod adapt;
#[cfg(feature = "cpal")]
mod cpal_device;
mod device;
mod engine;
mod error;
mod fake;
mod playback;
mod resample;
mod ring;

#[cfg(feature = "cpal")]
pub use cpal_device::{CpalDevice, CpalInput};
pub use device::{AudioDevice, DeviceConfig, InputCallback, OutputCallback};
pub use engine::{AudioEngine, CAPTURE_SAMPLE_RATE, EngineConfig};
pub use error::AudioError;
pub use fake::FakeDevice;
pub use playback::PlaybackBuffer;
pub use resample::Resampler;
