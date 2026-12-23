use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{Sender, channel};
use tokio::time::Instant;
use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_core::{
    AudioFrame, Error, Event, EventStream, Mark, Stt, SttEvent, TextKind, TurnGate, TurnId,
};

use crate::session::{CancelOnDrop, Talk};
use crate::{EngineEvent, EngineStage, TurnOutcome};

/// Audio frames the speech-to-text stage may leave unread before it counts as stuck, in
/// samples: 5 s.
const BACKLOG_SAMPLES: usize = 5 * CAPTURE_SAMPLE_RATE as usize;

fn failed(error: Error) -> TurnOutcome {
    TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error,
    }
}

/// The user's side of a turn: one run of the speech-to-text stage.
///
/// The utterance is finished once the user's turn is over and the stage has ended its stream.
/// The methods that may finish it return its text when they do.
pub(crate) struct Hearing {
    _cancel: CancelOnDrop,
    pub(crate) turn: TurnId,
    /// `None` once the stage has ended its stream.
    pub(crate) events: Option<EventStream<SttEvent>>,
    gate: TurnGate,
    audio: Option<Sender<AudioFrame>>,
    /// The finals so far, joined.
    settled: String,
    /// How long the finals were as they came, white space included.
    finals_len: usize,
    partial: String,
    /// The stage's estimate that the user is done, since they last began to speak.
    pub(crate) hint: Option<f32>,
    /// Stream time at which the speech began.
    pub(crate) began: Duration,
    /// Stream time at which the current silence began.
    pub(crate) silence_from: Option<Duration>,
    /// When the user's turn ended and the audio was closed.
    pub(crate) closed_at: Option<Instant>,
}

impl Hearing {
    pub(crate) fn start(
        stt: &dyn Stt,
        turn: TurnId,
        began: Duration,
        lead: impl ExactSizeIterator<Item = Vec<f32>>,
        frame_len: usize,
    ) -> Result<Self, TurnOutcome> {
        let (sender, audio) = channel(lead.len() + BACKLOG_SAMPLES.div_ceil(frame_len));
        let cancel = CancelOnDrop::default();
        let mut hearing = Self {
            events: Some(stt.run(audio.boxed(), cancel.token())),
            _cancel: cancel,
            turn,
            gate: TurnGate::new(),
            audio: Some(sender),
            settled: String::new(),
            finals_len: 0,
            partial: String::new(),
            hint: None,
            began,
            silence_from: None,
            closed_at: None,
        };
        for frame in lead {
            hearing.feed(frame)?;
        }
        Ok(hearing)
    }

    /// Passes audio on. A stage that has dropped its input wants no more of it.
    pub(crate) fn feed(&mut self, frame: Vec<f32>) -> Result<(), TurnOutcome> {
        let Some(audio) = &mut self.audio else {
            return Ok(());
        };
        match audio.try_send(AudioFrame::new(frame, CAPTURE_SAMPLE_RATE)) {
            Err(e) if e.is_full() => Err(failed(Error::Backend(
                "it left more than 5 s of audio unread".into(),
            ))),
            _ => Ok(()),
        }
    }

    /// The transcript so far.
    pub(crate) fn text(&self) -> String {
        joined(&self.settled, &self.partial)
    }

    /// Ends the user's turn, whose speech stopped at `speech_end`.
    pub(crate) fn close(
        &mut self,
        talk: &mut Talk,
        speech_end: Instant,
        now: Instant,
    ) -> Result<Option<String>, TurnOutcome> {
        talk.mark(self.turn, Mark::SpeechEnd, speech_end);
        talk.mark(self.turn, Mark::EndpointDecision, now);
        self.audio = None;
        self.closed_at = Some(now);
        self.finished()
    }

    fn finished(&self) -> Result<Option<String>, TurnOutcome> {
        if self.closed_at.is_none() || self.events.is_some() {
            return Ok(None);
        }
        if !self.partial.trim().is_empty() {
            return Err(failed(Error::Backend(
                "it ended its stream before its last words were final".into(),
            )));
        }
        Ok(Some(self.settled.clone()))
    }

    pub(crate) fn on_event(
        &mut self,
        item: Option<Result<Event<SttEvent>, Error>>,
        talk: &mut Talk,
    ) -> Result<Option<String>, TurnOutcome> {
        let Some(event) = item.transpose().map_err(failed)? else {
            self.events = None;
            return self.finished();
        };
        if !self.gate.admit(&event) {
            return Ok(None);
        }
        match event.kind {
            SttEvent::Final { text, .. } => {
                self.finals_len += text.len();
                self.settled = joined(&self.settled, &text);
                self.partial.clear();
            }
            SttEvent::Partial { text, .. } => self.partial = text,
            // The backend may count from the finals as it sent them or as they are joined here.
            SttEvent::Revision { replaces_from }
                if replaces_from < self.settled.len().max(self.finals_len) =>
            {
                return Err(failed(Error::Backend(
                    "it changed text that was already final".into(),
                )));
            }
            SttEvent::EndOfTurnHint { p } => {
                self.hint = Some(p);
                return Ok(None);
            }
            _ => return Ok(None),
        }
        talk.events.push(EngineEvent::Transcript {
            turn_id: self.turn,
            kind: TextKind::Partial,
            text: self.text(),
        });
        Ok(None)
    }
}

fn joined(first: &str, second: &str) -> String {
    let (first, second) = (first.trim(), second.trim());
    let gap = if first.is_empty() || second.is_empty() {
        ""
    } else {
        " "
    };
    format!("{first}{gap}{second}")
}
