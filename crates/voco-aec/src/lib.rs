//! Acoustic echo cancellation stage of the voco-rs voice pipeline.
//!
//! The [`Aec`] trait is a synchronous processor of fixed-length mono `f32`
//! frames: the caller feeds it what the speaker plays with
//! [`Aec::push_far_end`] and what the microphone captures with
//! [`Aec::process`], and gets the capture back with the echo removed.
//! [`Reframer`] turns audio chunks of any length into such frames.
//! [`PassthroughAec`] is a fake that copies the capture unchanged, for tests
//! and for pipelines that have no backend yet. Failures are [`AecError`].
//!
//! The crate has no dependencies. The design is described in
//! `docs/api-m7.md`.

mod aec;
mod error;
mod passthrough;
mod reframe;

pub use aec::Aec;
pub use error::AecError;
pub use passthrough::PassthroughAec;
pub use reframe::Reframer;
