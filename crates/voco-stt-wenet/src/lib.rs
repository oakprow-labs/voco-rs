//! Streaming English speech-to-text with a WeNet conformer.
//!
//! Work in progress: the crate has the parts around the model, not yet the model step that joins
//! them into an `Stt` stage. [`Fbank`] turns audio into the features the model reads, and
//! [`WenetModel::files`] lists the files it is loaded from.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the model step to come")
)]
mod chunker;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the model step to come")
)]
mod ctc;
mod fbank;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the model step to come")
)]
mod files;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the model step to come")
)]
mod tokens;

pub use fbank::Fbank;
pub use files::{ModelFile, WenetModel};
