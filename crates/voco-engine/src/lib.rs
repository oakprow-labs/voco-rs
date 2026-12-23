//! Runs a half-duplex spoken conversation. This is its listening half: speech in, transcripts
//! out. The replies come next.
//!
//! [`HalfDuplexEngine`] listens on an [`AudioEngine`](voco_audio::AudioEngine), cuts the
//! user's speech into utterances and has each one transcribed.
//!
//! # What a backend must do
//!
//! - **One run per utterance.** The engine starts [`Stt::run`](voco_core::Stt::run) when speech
//!   begins and closes the audio stream when the user's turn is over. The backend then answers
//!   with its `Final`, or ends its stream if it heard no words. The turn is over when the
//!   silence has lasted as long as the [`TurnEndDetector`](voco_vad::TurnEndDetector) asks.
//! - **Keep the model loaded.** Every turn starts a new run, so a backend loads
//!   its model once and shares it between runs.
//! - **Never block in a poll.** The stage is polled from the task that runs the audio. A backend that computes
//!   does so on a thread of its own, or it holds up the audio, the time limits and a stop.

mod engine;
mod event;
mod hearing;
mod options;
mod session;

pub use engine::HalfDuplexEngine;
pub use event::{EngineEvent, EngineStage, TurnOutcome};
pub use options::EngineOptions;
