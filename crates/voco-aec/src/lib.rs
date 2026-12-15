//! Acoustic echo cancellation stage of the voco-rs voice pipeline.

mod aec;
mod error;
mod passthrough;

pub use aec::Aec;
pub use error::AecError;
pub use passthrough::PassthroughAec;
