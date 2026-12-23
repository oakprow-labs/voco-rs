//! Runs a half-duplex spoken conversation. This is its listening half: speech in, transcripts
//! out. The replies come next.
//!
//! [`HalfDuplexEngine`] listens on an [`AudioEngine`](voco_audio::AudioEngine), cuts the
//! user's speech into utterances and has each one transcribed.
//!
//! # What a backend must do
//!
//! - **One run per utterance.** The engine starts [`Stt::run`](voco_core::Stt::run) when speech
//!   begins and closes the audio stream when the user's turn is over, which is when the silence
//!   has lasted as long as the [`TurnEndDetector`](voco_vad::TurnEndDetector) asks.
//! - **End the stream promptly after the last `Final`.** The transcript is every `Final` of the
//!   run, joined, and it is complete only when the backend ends its stream: until then the user
//!   waits, at most for [`EngineOptions::stt_limit`]. A backend that heard no words just ends its
//!   stream. Every `Partial` is settled by a later `Final`, or taken back by an empty one. A
//!   backend that ends its stream before the audio closes hears nothing more of the utterance.
//! - **Never change a `Final`.** A `Partial` or a `Final` that follows one holds only the text
//!   since then, not the whole transcript. A `Revision` whose `replaces_from`, a byte offset
//!   into the whole transcript, lies before the end of the last `Final` fails the turn. Any
//!   other one only announces that the next `Partial` or `Final` replaces the last `Partial`.
//! - **Read the audio as it comes.** The turn fails once more than 5 s of audio waits unread,
//!   also when the backend is slow to start reading.
//! - **Keep the model loaded.** Every turn starts a new run, so a backend loads
//!   its model once and shares it between runs.
//! - **Watch the cancel token.** The engine lets go of a run without waiting for it. A thread
//!   that goes on computing holds the shared model, and the next turn waits for it. That wait
//!   counts towards the 5 s of unread audio and the time limits.
//! - **Never block in a poll.** The stage is polled from the task that runs the audio. A backend
//!   that computes does so on a thread of its own, or it holds up the audio, the time limits and
//!   a stop.

mod engine;
mod event;
mod hearing;
mod options;
mod session;

pub use engine::HalfDuplexEngine;
pub use event::{EngineEvent, EngineStage, TurnOutcome};
pub use options::EngineOptions;
