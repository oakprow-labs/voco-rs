use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{Sender, channel};
use tokio::time::Instant;
use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_core::{AudioFrame, Error, EventStream, Stt, SttEvent, TurnGate, TurnId};

use crate::reply::Item;
use crate::session::CancelOnDrop;
use crate::{EngineStage, TurnOutcome};

/// Audio frames the speech-to-text stage may leave unread before it counts as stuck, in
/// samples: 5 s.
const BACKLOG_SAMPLES: usize = 5 * CAPTURE_SAMPLE_RATE as usize;

pub(crate) fn stt_failed(error: Error) -> TurnOutcome {
    TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error,
    }
}

/// What the user says in a turn or over a reply: one run of the speech-to-text stage.
///
/// It is finished once the audio is closed and the stage has ended its stream.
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
    /// When the audio was closed. The wait for the last words counts from then.
    pub(crate) closed_at: Option<Instant>,
}

impl Hearing {
    /// Starts a run that gets the frames of `lead` now and those `waiting` before the stage has
    /// a chance to read any.
    pub(crate) fn start(
        stt: &dyn Stt,
        turn: TurnId,
        began: Duration,
        lead: impl ExactSizeIterator<Item = Vec<f32>>,
        waiting: usize,
        frame_len: usize,
    ) -> Result<Self, TurnOutcome> {
        let backlog = BACKLOG_SAMPLES.div_ceil(frame_len);
        let (sender, audio) = channel(lead.len() + waiting + backlog);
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
            Err(e) if e.is_full() => Err(stt_failed(Error::Backend(
                "it left more than 5 s of audio unread".into(),
            ))),
            _ => Ok(()),
        }
    }

    /// The transcript so far.
    pub(crate) fn text(&self) -> String {
        joined(&self.settled, &self.partial)
    }

    /// Ends the audio. The stage may still have words to give.
    pub(crate) fn close(&mut self, now: Instant) {
        self.audio = None;
        self.closed_at = Some(now);
    }

    /// The whole transcript, once there will be no more of it.
    pub(crate) fn finished(&self) -> Result<Option<String>, TurnOutcome> {
        if self.closed_at.is_none() || self.events.is_some() {
            return Ok(None);
        }
        if !self.partial.trim().is_empty() {
            return Err(stt_failed(Error::Backend(
                "it ended its stream before its last words were final".into(),
            )));
        }
        Ok(Some(self.settled.clone()))
    }

    /// Takes in what the stage says and returns whether the transcript is a new one.
    pub(crate) fn on_event(&mut self, item: Item<SttEvent>) -> Result<bool, TurnOutcome> {
        let Some(event) = item.transpose().map_err(stt_failed)? else {
            self.events = None;
            return Ok(false);
        };
        if !self.gate.admit(&event) {
            return Ok(false);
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
                return Err(stt_failed(Error::Backend(
                    "it changed text that was already final".into(),
                )));
            }
            SttEvent::EndOfTurnHint { p } => {
                self.hint = Some(p);
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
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
