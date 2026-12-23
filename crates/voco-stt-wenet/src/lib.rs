//! Streaming English speech-to-text with a WeNet conformer.
//!
//! Work in progress: the crate has the parts around the model, not yet the model step that joins
//! them into an `Stt` stage. [`Fbank`] turns audio into the features the model reads.

mod fbank;

pub use fbank::Fbank;
