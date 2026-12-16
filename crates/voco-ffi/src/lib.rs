//! Safe session facade shared by the voco-rs bindings.
//!
//! [`Session`] runs the scripted fake conversation and hands its events out as
//! wire-format JSON lines (see `docs/api-m3b-wire.md`), with the audio they
//! refer to fetched by id. It holds no `unsafe` code; the C ABI in `voco-capi`
//! and later bindings wrap it. Names are working names and carry no stability
//! promise.

use std::collections::VecDeque;
use std::fmt;

use futures::executor::block_on;
use voco_core::{AudioFrame, CancelToken, EchoMid, ScriptedStt, ScriptedTts, SttEvent, TurnId};
use voco_wire::conversation_log;

/// Why a [`Session`] call failed.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionError {
    /// The call is not allowed in the session's current state.
    BadState(&'static str),
    /// The conversation pipeline failed.
    Backend(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadState(text) => write!(f, "bad state: {text}"),
            Self::Backend(text) => write!(f, "backend error: {text}"),
        }
    }
}

impl std::error::Error for SessionError {}

/// A scripted conversation: feed audio, finish the input, then pull events.
pub struct Session {
    input: Vec<AudioFrame>,
    finished: bool,
    cancel: CancelToken,
    events: VecDeque<String>,
    audio: Vec<AudioFrame>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("finished", &self.finished)
            .field("cancelled", &self.cancel.is_cancelled())
            .field("input_frames", &self.input.len())
            .field("queued_events", &self.events.len())
            .field("audio_frames", &self.audio.len())
            .finish()
    }
}

fn scripted_stt() -> ScriptedStt {
    ScriptedStt::new(
        TurnId(1),
        vec![
            SttEvent::SpeechStarted,
            SttEvent::Partial {
                text: "hello th".into(),
                stable_prefix_len: 5,
            },
            SttEvent::Final {
                text: "hello there".into(),
                start_ms: 0,
                end_ms: 900,
            },
            SttEvent::SpeechStopped,
        ],
    )
}

impl Session {
    /// Creates a session that runs the scripted fake conversation.
    pub fn scripted() -> Self {
        Self {
            input: Vec::new(),
            finished: false,
            cancel: CancelToken::new(),
            events: VecDeque::new(),
            audio: Vec::new(),
        }
    }

    /// Appends an input frame. Fails with [`SessionError::BadState`] after
    /// [`Session::finish`].
    pub fn feed(&mut self, frame: AudioFrame) -> Result<(), SessionError> {
        if self.finished {
            return Err(SessionError::BadState("input already finished"));
        }
        self.input.push(frame);
        Ok(())
    }

    /// Ends the input and runs the conversation to completion, blocking the
    /// calling thread. Events are then ready to pull. Fails with
    /// [`SessionError::BadState`] when called twice.
    pub fn finish(&mut self) -> Result<(), SessionError> {
        if self.finished {
            return Err(SessionError::BadState("input already finished"));
        }
        self.finished = true;
        let log = block_on(conversation_log(
            &scripted_stt(),
            &EchoMid::new(),
            &ScriptedTts::new(),
            std::mem::take(&mut self.input),
            self.cancel.clone(),
        ))
        .map_err(|e| SessionError::Backend(format!("{e:?}")))?;
        self.events = log.lines.into();
        self.audio = log.audio;
        Ok(())
    }

    /// Stops the conversation and drops queued events and audio. Idempotent.
    ///
    /// Before [`Session::finish`], later input is still accepted but the
    /// session yields no events; after it, input is a state error as before.
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.events.clear();
        self.audio.clear();
    }

    /// The next event as one JSON line without its newline, left queued.
    pub fn peek_event(&self) -> Option<&str> {
        self.events.front().map(String::as_str)
    }

    /// Drops the next event, if any.
    pub fn pop_event(&mut self) {
        self.events.pop_front();
    }

    /// The audio frame an event refers to by `id`, or `None` if there is none.
    pub fn audio(&self, id: u64) -> Option<&AudioFrame> {
        self.audio.get(usize::try_from(id).ok()?)
    }
}
