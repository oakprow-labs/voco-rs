use std::collections::VecDeque;

use futures::executor::block_on;
use voco_core::{AudioFrame, CancelToken, EchoMid, ScriptedStt, ScriptedTts, SttEvent, TurnId};
use voco_wire::conversation_log;

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError {
    BadState(&'static str),
    Backend(String),
}

pub struct Session {
    input: Vec<AudioFrame>,
    finished: bool,
    cancel: CancelToken,
    events: VecDeque<String>,
    audio: Vec<AudioFrame>,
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
    pub fn scripted() -> Self {
        Self {
            input: Vec::new(),
            finished: false,
            cancel: CancelToken::new(),
            events: VecDeque::new(),
            audio: Vec::new(),
        }
    }

    pub fn feed(&mut self, frame: AudioFrame) -> Result<(), SessionError> {
        if self.finished {
            return Err(SessionError::BadState("input already finished"));
        }
        self.input.push(frame);
        Ok(())
    }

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

    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.events.clear();
        self.audio.clear();
    }

    pub fn peek_event(&self) -> Option<&str> {
        self.events.front().map(String::as_str)
    }

    pub fn pop_event(&mut self) {
        self.events.pop_front();
    }

    pub fn audio(&self, id: u64) -> Option<&AudioFrame> {
        self.audio.get(usize::try_from(id).ok()?)
    }
}
