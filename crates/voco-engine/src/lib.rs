//! Runs a half-duplex spoken conversation over any `Stt`, `Mid` and `Tts`.
//!
//! [`HalfDuplexEngine`] listens on an [`AudioEngine`](voco_audio::AudioEngine), cuts the
//! user's speech into utterances, and speaks the reply to each one before it listens again.
//! It is the only place where the stages of the pipeline run together.
//!
//! # What a backend must do
//!
//! - **One run per utterance.** The engine starts [`Stt::run`](voco_core::Stt::run) when speech
//!   begins and closes the audio stream when the user's turn is over. The backend then answers
//!   with its `Final`, or ends its stream if it heard no words. The turn is over when the
//!   silence has lasted as long as the [`TurnEndDetector`](voco_vad::TurnEndDetector) asks.
//! - **Keep the model loaded.** Every turn starts a new run of each stage, so a backend loads
//!   its model once and shares it between runs.
//! - **Never block in a poll.** All stages are polled from one task. A backend that computes
//!   does so on a thread of its own, or it holds up the audio, the time limits and a stop.

mod engine;
mod event;
mod hearing;
mod options;
mod reply;
mod session;

pub use engine::HalfDuplexEngine;
pub use event::{EngineEvent, EngineStage, TurnOutcome};
pub use options::EngineOptions;
