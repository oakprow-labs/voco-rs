use crate::AudioError;

/// Called on the device's output thread for each period with a buffer to fill with mono `f32` samples at the device rate. The callback overwrites the part it has audio for and leaves the rest untouched.
pub type OutputCallback = Box<dyn FnMut(&mut [f32]) + Send>;
/// Called on the device's input thread with each period of captured mono `f32` samples at the device rate.
pub type InputCallback = Box<dyn FnMut(&[f32]) + Send>;

/// Format of a device: mono `f32` samples at one sample rate, delivered in periods of a fixed number of frames. `Default` is 48000 Hz and 480 frames (10 ms).
///
/// Build one with [`DeviceConfig::new`] or `Default` and the `with_*` setters; the struct is `#[non_exhaustive]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeviceConfig {
    /// Samples per second, per channel. Must be non-zero for a device to start.
    pub sample_rate: u32,
    /// Frames in each output and input callback period. Must be non-zero for a device to start.
    pub buffer_frames: usize,
}

impl DeviceConfig {
    /// Returns a config with the given sample rate in Hz and period length in frames.
    pub fn new(sample_rate: u32, buffer_frames: usize) -> Self {
        Self {
            sample_rate,
            buffer_frames,
        }
    }

    /// Returns the config with `sample_rate` replaced.
    pub fn with_sample_rate(mut self, sample_rate: u32) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    /// Returns the config with `buffer_frames` replaced.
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

/// A source of timed audio callbacks: a real device or the virtual-clock [`FakeDevice`](crate::FakeDevice).
///
/// The engine does not own the device, so a test can keep driving a fake clock while the engine runs.
pub trait AudioDevice {
    /// The format the device runs at. The engine reads it once, at start.
    fn config(&self) -> DeviceConfig;
    /// Starts the device, which from then on calls `output` to fetch speaker audio and `input` with captured audio. Fails with [`AudioError::InvalidConfig`] for a config the device cannot run, or [`AudioError::Device`] when the backend cannot start.
    fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError>;
}
