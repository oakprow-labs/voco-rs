use std::task::{Context, Poll};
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

/// One run of the speech-to-text stage.
pub(crate) struct Run {
    _cancel: CancelOnDrop,
    /// `None` once the stage has ended its stream.
    events: Option<EventStream<SttEvent>>,
    gate: TurnGate,
    /// `None` once the audio is closed.
    audio: Option<Sender<AudioFrame>>,
    /// The finals so far, joined.
    settled: String,
    /// How long the finals were as they came, white space included.
    finals_len: usize,
    partial: String,
    /// The stage's estimate that the user is done, since they last began to speak.
    hint: Option<f32>,
}

impl Run {
    /// Starts a run that gets the frames of `lead` now and those `waiting` before the stage has
    /// a chance to read any.
    pub(crate) fn start(
        stt: &dyn Stt,
        lead: impl ExactSizeIterator<Item = Vec<f32>>,
        waiting: usize,
        frame_len: usize,
    ) -> Result<Self, TurnOutcome> {
        let backlog = BACKLOG_SAMPLES.div_ceil(frame_len);
        let (sender, audio) = channel(lead.len() + waiting + backlog);
        let cancel = CancelOnDrop::default();
        let mut run = Self {
            events: Some(stt.run(audio.boxed(), cancel.token())),
            _cancel: cancel,
            gate: TurnGate::new(),
            audio: Some(sender),
            settled: String::new(),
            finals_len: 0,
            partial: String::new(),
            hint: None,
        };
        for frame in lead {
            run.feed(frame)?;
        }
        Ok(run)
    }

    /// Passes audio on. A stage that has dropped its input wants no more of it.
    fn feed(&mut self, frame: Vec<f32>) -> Result<(), TurnOutcome> {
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

    /// Takes in what the stage says and returns whether the transcript is a new one.
    fn on_event(&mut self, item: Item<SttEvent>) -> Result<bool, TurnOutcome> {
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

/// What the user says in a turn or over a reply.
///
/// One run of the speech-to-text stage hears it. Only the audio of a sound over the reply may be
/// closed before it is known that a turn begins with it. If the user goes on, another run hears
/// that. The transcript is finished once the audio is closed and every run has ended its stream.
pub(crate) struct Hearing {
    pub(crate) turn: TurnId,
    /// In the order of what they hear. Only the last one may still get audio.
    runs: Vec<Run>,
    /// The user went on speaking after the audio of the last run was closed.
    pub(crate) unheard: bool,
    /// Stream time at which the speech began.
    pub(crate) began: Duration,
    /// Stream time at which the current silence began.
    pub(crate) silence_from: Option<Duration>,
    /// When the audio was closed. The wait for the last words counts from then. It is `None` for
    /// a turn that is not over, though its last run may get no more audio.
    pub(crate) closed_at: Option<Instant>,
}

impl Hearing {
    pub(crate) fn new(turn: TurnId, began: Duration, run: Run) -> Self {
        Self {
            turn,
            runs: vec![run],
            unheard: false,
            began,
            silence_from: None,
            closed_at: None,
        }
    }

    /// Whether a run is getting the audio.
    pub(crate) fn is_fed(&self) -> bool {
        self.runs.last().is_some_and(|run| run.audio.is_some())
    }

    pub(crate) fn feed(&mut self, frame: Vec<f32>) -> Result<(), TurnOutcome> {
        self.runs.last_mut().map_or(Ok(()), |run| run.feed(frame))
    }

    /// Notes that the user has begun to speak again after a silence.
    pub(crate) fn speaks_again(&mut self) {
        self.silence_from = None;
        if let Some(run) = self.runs.last_mut() {
            run.hint = None;
        }
    }

    /// Lets `run` hear what follows. The runs before it may still have words to give.
    pub(crate) fn add_run(&mut self, run: Run) {
        self.runs.push(run);
        self.unheard = false;
    }

    /// The stage's estimate that the user is done.
    pub(crate) fn hint(&self) -> Option<f32> {
        self.runs.last().and_then(|run| run.hint)
    }

    /// The transcript so far.
    pub(crate) fn text(&self) -> String {
        self.runs.iter().fold(String::new(), |text, run| {
            joined(&text, &joined(&run.settled, &run.partial))
        })
    }

    /// Ends the audio. The stage may still have words to give.
    pub(crate) fn close(&mut self, now: Instant) {
        if let Some(run) = self.runs.last_mut() {
            run.audio = None;
        }
        self.closed_at = Some(now);
    }

    /// Whether the stage has ended all its streams.
    pub(crate) fn is_complete(&self) -> bool {
        self.runs.iter().all(|run| run.events.is_none())
    }

    /// The whole transcript, once there will be no more of it.
    pub(crate) fn finished(&self) -> Result<Option<String>, TurnOutcome> {
        if self.closed_at.is_none() || !self.is_complete() {
            return Ok(None);
        }
        if self.runs.iter().any(|run| !run.partial.trim().is_empty()) {
            return Err(stt_failed(Error::Backend(
                "it ended its stream before its last words were final".into(),
            )));
        }
        Ok(Some(self.text()))
    }

    /// The next thing the stage says, and the number of the run that says it.
    pub(crate) fn poll_event(&mut self, cx: &mut Context<'_>) -> Poll<(usize, Item<SttEvent>)> {
        for (number, run) in self.runs.iter_mut().enumerate() {
            if let Some(events) = &mut run.events
                && let Poll::Ready(item) = events.poll_next_unpin(cx)
            {
                return Poll::Ready((number, item));
            }
        }
        Poll::Pending
    }

    /// Takes in what run `number` says and returns whether the transcript is a new one.
    pub(crate) fn on_event(
        &mut self,
        number: usize,
        item: Item<SttEvent>,
    ) -> Result<bool, TurnOutcome> {
        self.runs
            .get_mut(number)
            .map_or(Ok(false), |run| run.on_event(item))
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
