use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::channel::mpsc;
use futures::{StreamExt, stream};
use serde_json::Value;
use tokio::sync::watch;
use tokio::task::AbortHandle;
use voco_core::{
    CancelTarget, CancelToken, Event, Mid, MidInput, MidOutput, TextKind, Tts, TtsInput, TtsOutput,
    TurnGate, TurnId,
};
use voco_wire::{Encoder, WireKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Idle,
    Responding,
    Cancelled,
}

impl State {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Responding => "responding",
            Self::Cancelled => "cancelled",
        }
    }
}

struct Turn {
    id: TurnId,
    cancel: CancelToken,
    task: Option<AbortHandle>,
    next_mid_seq: u64,
}

pub(crate) struct Session {
    state: State,
    events: Vec<Value>,
    encoder: Encoder,
    mid_gate: TurnGate,
    tts_gate: TurnGate,
    turn: Option<Turn>,
    next_turn: u64,
    changes: watch::Sender<u64>,
}

pub(crate) type SharedSession = Arc<Mutex<Session>>;

pub(crate) fn lock(session: &SharedSession) -> MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) enum SendError {
    Cancelled,
    Busy,
}

pub(crate) struct Page {
    pub(crate) events: Vec<Value>,
    pub(crate) next_cursor: usize,
    pub(crate) state: State,
}

impl Session {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Idle,
            events: Vec::new(),
            encoder: Encoder::new(),
            mid_gate: TurnGate::new(),
            tts_gate: TurnGate::new(),
            turn: None,
            next_turn: 0,
            changes: watch::Sender::new(0),
        }
    }

    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    pub(crate) fn state(&self) -> State {
        self.state
    }

    pub(crate) fn page(&self, cursor: usize) -> Option<Page> {
        let events = self.events.get(cursor..)?.to_vec();
        Some(Page {
            events,
            next_cursor: self.events.len(),
            state: self.state,
        })
    }

    pub(crate) fn begin_turn(&mut self) -> Result<(TurnId, CancelToken), SendError> {
        match self.state {
            State::Cancelled => return Err(SendError::Cancelled),
            State::Responding => return Err(SendError::Busy),
            State::Idle => {}
        }
        let id = TurnId(self.next_turn);
        self.next_turn += 1;
        let cancel = CancelToken::new();
        self.turn = Some(Turn {
            id,
            cancel: cancel.clone(),
            task: None,
            next_mid_seq: 0,
        });
        self.state = State::Responding;
        Ok((id, cancel))
    }

    fn attach_task(&mut self, id: TurnId, task: AbortHandle) {
        match &mut self.turn {
            Some(turn) if turn.id == id => turn.task = Some(task),
            _ => task.abort(),
        }
    }

    pub(crate) fn cancel(&mut self) -> Option<TurnId> {
        self.state = State::Cancelled;
        self.changed();
        let turn = self.turn.take()?;
        turn.cancel.cancel();
        self.mid_gate.cancel(CancelTarget::Turn(turn.id));
        self.tts_gate.cancel(CancelTarget::Turn(turn.id));
        if let Some(task) = turn.task {
            task.abort();
        }
        Some(turn.id)
    }

    fn abandon_turn(&mut self, id: TurnId) {
        let Some(seq) = self
            .turn
            .as_ref()
            .filter(|turn| turn.id == id)
            .map(|turn| turn.next_mid_seq)
        else {
            return;
        };
        let message = "the turn stopped unexpectedly".to_owned();
        let error = Event::new(id, seq, MidOutput::Error { message });
        if !self.record(&error, GateOf::Mid) && seq == u64::MAX {
            self.push(&error);
        }
        self.finish_turn(id);
    }

    fn finish_turn(&mut self, id: TurnId) {
        if self.turn.as_ref().is_some_and(|turn| turn.id == id) {
            self.turn = None;
            self.state = State::Idle;
            self.changed();
        }
    }

    fn record<T: WireKind>(&mut self, event: &Event<T>, kind: GateOf) -> bool {
        let gate = match kind {
            GateOf::Mid => &mut self.mid_gate,
            GateOf::Tts => &mut self.tts_gate,
        };
        if self.state != State::Responding || !gate.admit(event) {
            return false;
        }
        if let (GateOf::Mid, Some(turn)) = (kind, &mut self.turn) {
            turn.next_mid_seq = event.seq.saturating_add(1);
        }
        let encoded = match self.encoder.encode(event) {
            Ok(encoded) => encoded,
            Err(error) => {
                if kind == GateOf::Mid {
                    let message = format!("mid event {} could not be sent: {error}", event.seq);
                    let error = Event::new(
                        event.turn_id,
                        event.seq.saturating_add(1),
                        MidOutput::Error { message },
                    );
                    if event.seq == u64::MAX {
                        self.push(&error);
                    } else {
                        self.record(&error, GateOf::Mid);
                    }
                }
                return false;
            }
        };
        self.store(&encoded.json)
    }

    fn push(&mut self, event: &Event<MidOutput>) {
        if let Ok(encoded) = self.encoder.encode(event) {
            self.store(&encoded.json);
        }
    }

    fn store(&mut self, json: &str) -> bool {
        let Ok(value) = serde_json::from_str(json) else {
            return false;
        };
        self.events.push(value);
        self.changed();
        true
    }
}

struct TurnGuard {
    session: SharedSession,
    id: TurnId,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        lock(&self.session).abandon_turn(self.id);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateOf {
    Mid,
    Tts,
}

pub(crate) struct Backends {
    pub(crate) mid: Arc<dyn Mid>,
    pub(crate) tts: Arc<dyn Tts>,
    pub(crate) realtime: bool,
}

pub(crate) fn spawn_turn(
    backends: &Backends,
    session: &SharedSession,
    id: TurnId,
    cancel: CancelToken,
    text: String,
) {
    let guard = TurnGuard {
        session: Arc::clone(session),
        id,
    };
    let input = stream::iter([Event::new(
        id,
        0,
        MidInput::UserText {
            kind: TextKind::Final,
            text,
            speculative: false,
        },
    )])
    .boxed();
    let mid_out = backends.mid.run(input, cancel.clone());
    let (tts_in, tts_rx) = mpsc::unbounded();
    let tts_out = backends.tts.run(tts_rx.boxed(), cancel);
    let task = tokio::spawn(run_turn(guard, mid_out, tts_in, tts_out, backends.realtime));
    lock(session).attach_task(id, task.abort_handle());
}

async fn run_turn(
    guard: TurnGuard,
    mid_out: voco_core::EventStream<MidOutput>,
    tts_in: mpsc::UnboundedSender<Event<TtsInput>>,
    tts_out: voco_core::EventStream<TtsOutput>,
    realtime: bool,
) {
    let TurnGuard { session, id } = &guard;
    futures::join!(
        drive_mid(session, *id, mid_out, tts_in),
        drive_tts(session, tts_out, realtime),
    );
    lock(session).finish_turn(*id);
}

async fn drive_mid(
    session: &SharedSession,
    id: TurnId,
    mut mid_out: voco_core::EventStream<MidOutput>,
    tts_in: mpsc::UnboundedSender<Event<TtsInput>>,
) {
    let mut next_seq = 0;
    let mut tts_seq = 0;
    while let Some(item) = mid_out.next().await {
        let event = match item {
            Ok(event) => event,
            Err(error) => Event::new(
                id,
                next_seq,
                MidOutput::Error {
                    message: format!("{error:?}"),
                },
            ),
        };
        let event = if event.seq == u64::MAX
            && !matches!(event.kind, MidOutput::Done { .. } | MidOutput::Error { .. })
        {
            let message = "mid event seqs are used up".to_owned();
            Event::new(id, u64::MAX, MidOutput::Error { message })
        } else {
            event
        };
        next_seq = event.seq.saturating_add(1);
        if !lock(session).record(&event, GateOf::Mid) {
            return;
        }
        let input = match event.kind {
            MidOutput::TextDelta { text } => TtsInput::Text { delta: text },
            MidOutput::Done { .. } => TtsInput::Flush,
            MidOutput::Error { .. } => return,
            _ => continue,
        };
        let flush = input == TtsInput::Flush;
        if tts_in
            .unbounded_send(Event::new(id, tts_seq, input))
            .is_err()
            || flush
        {
            return;
        }
        tts_seq += 1;
    }
}

async fn drive_tts(
    session: &SharedSession,
    mut tts_out: voco_core::EventStream<TtsOutput>,
    realtime: bool,
) {
    while let Some(Ok(event)) = tts_out.next().await {
        if !lock(session).record(&event, GateOf::Tts) {
            return;
        }
        if let TtsOutput::Audio { frame, .. } = &event.kind
            && realtime
            && frame.sample_rate > 0
        {
            let seconds = frame.samples.len() as f64 / f64::from(frame.sample_rate);
            tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
        }
    }
}
