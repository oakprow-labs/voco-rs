/// Why an audio operation failed.
///
/// The enum is `#[non_exhaustive]`; each variant carries a message for people, not for matching.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioError {
    /// A configuration value is out of range, such as a zero sample rate, buffer or capacity, or a resampling ratio the filter cannot represent.
    InvalidConfig(String),
    /// The resampler failed while processing audio.
    Resample(String),
    /// The audio backend failed: no device, a stream that would not start, or a device that was already started.
    Device(String),
}
