#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioError {
    InvalidConfig(String),
    Resample(String),
    Device(String),
}
