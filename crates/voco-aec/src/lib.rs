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
//! With the `sonora` feature, `SonoraAec` is a real backend: the pure Rust
//! AEC3 echo canceller of the `sonora` crate. Without it the crate has no
//! dependencies. The design is described in
//! `docs/api-m7.md`.

mod aec;
mod error;
mod passthrough;
mod reframe;
#[cfg(feature = "sonora")]
mod sonora;

pub use aec::Aec;
pub use error::AecError;
pub use passthrough::PassthroughAec;
pub use reframe::Reframer;
#[cfg(feature = "sonora")]
pub use sonora::SonoraAec;
