//! Runs a spoken conversation over any `Stt`, `Mid` and `Tts`.
//!
//! An engine listens on an [`AudioEngine`](voco_audio::AudioEngine), cuts the user's speech into
//! utterances, and speaks the reply to each one. It is the only place where the stages of the
//! pipeline run together. There are two:
//!
//! - [`HalfDuplexEngine`] takes the microphone as it is and ignores it during replies.
//! - [`FullDuplexEngine`] takes the agent's own voice out of it with an echo canceller and
//!   listens during replies too. A sound over the reply pauses it, and words may end it and be
//!   the next turn.
//!
//! # What a backend must do
//!
//! - **One run per utterance.** The engine starts [`Stt::run`](voco_core::Stt::run) when speech
//!   begins and closes the audio stream when the user's turn is over, which is when the silence
//!   has lasted as long as the [`TurnEndDetector`](voco_vad::TurnEndDetector) asks. A sound over
//!   the reply is a run of its own, whose audio closes as soon as the endpointer reports the end
//!   of the sound. The reply stands still until that run ends. If its words interrupt the reply,
//!   the run is the first of the next turn. If its audio is still open, it goes on until that turn
//!   is over. If it is closed and the user goes on, a second run gets the rest, and the texts of
//!   both are joined. The first may still be computing then.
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
//!   also when the backend is slow to start reading. Audio that a [`FullDuplexEngine`] already
//!   had when the run began, because the user spoke before their last transcript was there, comes
//!   at once and does not count.
//! - **Give partials.** A [`FullDuplexEngine`] takes a sound over the reply that goes on for 2.5 s
//!   without a word for noise, and the reply goes on. The time is the `min_speech_ms` and the
//!   `resume_timeout_ms` of [`EngineOptions::overlap`] together. A backend that gives words only
//!   once the audio has closed cannot be interrupted by a longer sentence.
//! - **Expect the history before the text.** From the second turn on, the input of a
//!   [`Mid`](voco_core::Mid) starts with [`MidInput::History`](voco_core::MidInput::History),
//!   which holds what was said before. The text to answer comes after it. A turn without words
//!   does not count. A reply that was interrupted is in it as far as it was heard, and nothing
//!   else tells the middle: its run is cancelled, so it gets no
//!   [`MidInput::Interrupted`](voco_core::MidInput::Interrupted).
//! - **Say when it is done.** A [`Mid`](voco_core::Mid) ends its reply with `Done`. A
//!   [`Tts`](voco_core::Tts) speaks every phrase and answers `Flush` with one `Done`, after the
//!   last audio. Either is an error if its stream ends first. A reply is cut off at
//!   [`EngineOptions::max_reply`].
//! - **Keep the model loaded.** Every turn starts a new run of each stage, so a backend loads
//!   its model once and shares it between runs.
//! - **Watch the cancel token.** The engine lets go of a run without waiting for it. A thread
//!   that goes on computing holds the shared model, and the next turn waits for it. That wait
//!   counts towards the 5 s of unread audio and the time limits.
//! - **Never block in a poll.** All stages are polled from the task that runs the audio. A
//!   backend that computes does so on a thread of its own, or it holds up the audio, the time
//!   limits and a stop.

mod engine;
mod event;
mod full_duplex;
mod hearing;
mod microphone;
mod options;
mod overlap;
mod parts;
mod reply;
mod session;

pub use engine::HalfDuplexEngine;
pub use event::{EngineEvent, EngineStage, TurnOutcome};
pub use full_duplex::FullDuplexEngine;
pub use options::EngineOptions;
