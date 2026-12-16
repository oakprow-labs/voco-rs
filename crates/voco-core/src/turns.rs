//! Turn bookkeeping: event numbering, the cancel filter and the turn state machine.
//!
//! [`TurnManager`] is a pure state machine: it takes [`TurnSignal`]s and returns the
//! [`TurnAction`]s the caller must carry out. It starts no tasks and does no I/O.

use std::collections::{HashMap, HashSet};

use crate::types::{CancelTarget, CancelToken, Error, Event, SpecId, TurnId};

/// Stamps payloads with a per-turn sequence number.
///
/// Numbers start at 0 for each turn and rise by 1, independently for every turn.
#[derive(Debug, Default)]
pub struct EventBus {
    next_seq: HashMap<TurnId, u64>,
}

impl EventBus {
    /// Creates a bus with no turns numbered yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps `kind` as the next event of `turn_id`: `seq` 0 the first time, then 1, 2 and so on.
    pub fn emit<T>(&mut self, turn_id: TurnId, kind: T) -> Event<T> {
        let next = self.next_seq.entry(turn_id).or_insert(0);
        let seq = *next;
        *next += 1;
        Event::new(turn_id, seq, kind)
    }
}

/// Filter that drops late events of cancelled turns and out-of-order events.
///
/// Seq is monotonic within one stream, so a gate filters one stream: STT, middle and TTS
/// output each need their own.
#[derive(Debug, Default)]
pub struct TurnGate {
    cancelled_turns: HashSet<TurnId>,
    cancelled_specs: HashSet<SpecId>,
    last_seq: HashMap<TurnId, u64>,
}

impl TurnGate {
    /// Creates a gate with nothing cancelled and no events seen.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `target` as cancelled for good.
    ///
    /// Returns `true` the first time and `false` if it was already cancelled, in which case
    /// nothing changes.
    pub fn cancel(&mut self, target: CancelTarget) -> bool {
        match target {
            CancelTarget::Turn(id) => self.cancelled_turns.insert(id),
            CancelTarget::Spec(id) => self.cancelled_specs.insert(id),
        }
    }

    /// Returns `true` if `target` has been cancelled.
    pub fn is_cancelled(&self, target: CancelTarget) -> bool {
        match target {
            CancelTarget::Turn(id) => self.cancelled_turns.contains(&id),
            CancelTarget::Spec(id) => self.cancelled_specs.contains(&id),
        }
    }

    pub(crate) fn would_admit<T>(&self, event: &Event<T>) -> bool {
        !self.cancelled_turns.contains(&event.turn_id)
            && self
                .last_seq
                .get(&event.turn_id)
                .is_none_or(|last| event.seq > *last)
    }

    /// Decides whether `event` may pass, and records it if so.
    ///
    /// Returns `false` for an event of a cancelled turn, and for one whose `seq` is not above
    /// the highest already admitted for its turn (a duplicate or a reordered late event). The
    /// first event of a turn may have any `seq`. A refused event is not recorded. Only turns
    /// are checked: cancelling a speculation does not stop its turn's events.
    pub fn admit<T>(&mut self, event: &Event<T>) -> bool {
        if !self.would_admit(event) {
            return false;
        }
        self.last_seq.insert(event.turn_id, event.seq);
        true
    }
}

/// Where a conversation turn stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnState {
    /// Nobody is speaking and no turn is running.
    Listening,
    /// The user is speaking.
    UserSpeaking,
    /// The user is still speaking and a speculative run is under way on a stable partial.
    Speculating,
    /// The agent is answering and playback is running.
    AgentSpeaking,
    /// The user spoke over the agent and playback is paused until the overlap is classified.
    AgentPaused,
}

/// An input to the turn state machine.
///
/// A signal that the current state does not accept makes [`TurnManager::handle`] return
/// [`Error::InvalidTransition`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnSignal {
    /// Speech was detected.
    SpeechStarted,
    /// A partial transcript has a stable prefix worth speculating on.
    StablePartial,
    /// The user has finished speaking.
    EndOfTurn,
    /// The agent's reply has been fully played.
    AgentFinished,
    /// The overlap was a backchannel ("mm-hm") or noise, so the agent carries on.
    BackchannelOrNoise,
    /// The overlap was a real interruption.
    InterruptionConfirmed,
}

/// Something the caller must do after a [`TurnSignal`]; see [`TurnManager::handle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnAction {
    /// Begin the turn with this id.
    StartTurn(TurnId),
    /// Begin a speculative run with this id.
    StartSpeculation(SpecId),
    /// Cancel this turn or speculation. The manager has already applied it to its own gate
    /// and token.
    Cancel(CancelTarget),
    /// Pause audio playback; reversible.
    PausePlayback,
    /// Resume audio playback from where it paused.
    ResumePlayback,
    /// Throw away audio that is queued for playback.
    FlushPlayback,
}

/// State machine for the turn flow of a conversation.
///
/// It allocates [`TurnId`]s and [`SpecId`]s in order from 0, filters late events with its
/// own [`TurnGate`] and holds a [`CancelToken`] for the current turn. It does not drive
/// any stage itself.
#[derive(Debug)]
pub struct TurnManager {
    gate: TurnGate,
    token: CancelToken,
    state: TurnState,
    turn: TurnId,
    spec: SpecId,
    next_turn: u64,
    next_spec: u64,
}

impl Default for TurnManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnManager {
    /// Creates a manager in [`TurnState::Listening`] with nothing cancelled.
    pub fn new() -> Self {
        Self {
            gate: TurnGate::new(),
            token: CancelToken::new(),
            state: TurnState::Listening,
            turn: TurnId(0),
            spec: SpecId(0),
            next_turn: 0,
            next_spec: 0,
        }
    }

    /// Returns the current state.
    pub fn state(&self) -> TurnState {
        self.state
    }

    /// Returns the id of the live turn, or `None` while [`TurnState::Listening`].
    ///
    /// After `AgentFinished` the finished turn's id is no longer reported.
    pub fn current_turn(&self) -> Option<TurnId> {
        (self.state != TurnState::Listening).then_some(self.turn)
    }

    /// Applies `signal` and returns the actions to carry out, in order.
    ///
    /// Transitions:
    ///
    /// - `Listening` + `SpeechStarted`: `UserSpeaking`, `StartTurn`.
    /// - `UserSpeaking` + `StablePartial`: `Speculating`, `StartSpeculation`.
    /// - `Speculating` + `SpeechStarted`: `UserSpeaking`, `Cancel` of the speculation.
    /// - `UserSpeaking` or `Speculating` + `EndOfTurn`: `AgentSpeaking`, no actions.
    /// - `AgentSpeaking` + `AgentFinished`: `Listening`, no actions.
    /// - `AgentSpeaking` + `SpeechStarted`: `AgentPaused`, `PausePlayback`.
    /// - `AgentPaused` + `BackchannelOrNoise`: `AgentSpeaking`, `ResumePlayback`.
    /// - `AgentSpeaking` or `AgentPaused` + `InterruptionConfirmed`: `UserSpeaking`,
    ///   `Cancel` of the old turn, `FlushPlayback`, `StartTurn` of a new one. The old turn's
    ///   token is cancelled and replaced.
    ///
    /// # Errors
    ///
    /// Any other pair returns [`Error::InvalidTransition`] and leaves the state unchanged,
    /// so a repeated `InterruptionConfirmed` cancels nothing twice.
    pub fn handle(&mut self, signal: TurnSignal) -> Result<Vec<TurnAction>, Error> {
        use TurnSignal as S;
        use TurnState as St;
        let (next, actions) = match (self.state, signal) {
            (St::Listening, S::SpeechStarted) => (
                St::UserSpeaking,
                vec![TurnAction::StartTurn(self.start_turn())],
            ),
            (St::UserSpeaking, S::StablePartial) => {
                let spec = SpecId(self.next_spec);
                self.next_spec += 1;
                self.spec = spec;
                (St::Speculating, vec![TurnAction::StartSpeculation(spec)])
            }
            (St::Speculating, S::SpeechStarted) => (
                St::UserSpeaking,
                vec![self.cancel(CancelTarget::Spec(self.spec))],
            ),
            (St::UserSpeaking | St::Speculating, S::EndOfTurn) => (St::AgentSpeaking, vec![]),
            (St::AgentSpeaking, S::AgentFinished) => (St::Listening, vec![]),
            (St::AgentSpeaking, S::SpeechStarted) => {
                (St::AgentPaused, vec![TurnAction::PausePlayback])
            }
            (St::AgentPaused, S::BackchannelOrNoise) => {
                (St::AgentSpeaking, vec![TurnAction::ResumePlayback])
            }
            (St::AgentSpeaking | St::AgentPaused, S::InterruptionConfirmed) => {
                let cancel = self.cancel(CancelTarget::Turn(self.turn));
                self.token.cancel();
                self.token = CancelToken::new();
                let start = TurnAction::StartTurn(self.start_turn());
                (
                    St::UserSpeaking,
                    vec![cancel, TurnAction::FlushPlayback, start],
                )
            }
            (state, signal) => {
                return Err(Error::InvalidTransition(format!("{signal:?} in {state:?}")));
            }
        };
        self.state = next;
        Ok(actions)
    }

    /// Filters one stream's `event` through the manager's [`TurnGate`]; see [`TurnGate::admit`].
    ///
    /// Events of a turn cancelled by an interruption are refused.
    pub fn admit<T>(&mut self, event: &Event<T>) -> bool {
        self.gate.admit(event)
    }

    /// Returns a clone of the current turn's token.
    ///
    /// It is cancelled when that turn is cancelled by an interruption; the next turn gets a
    /// fresh token, so take a new clone after `StartTurn`.
    pub fn cancel_token(&self) -> CancelToken {
        self.token.clone()
    }

    fn start_turn(&mut self) -> TurnId {
        self.turn = TurnId(self.next_turn);
        self.next_turn += 1;
        self.turn
    }

    fn cancel(&mut self, target: CancelTarget) -> TurnAction {
        self.gate.cancel(target);
        TurnAction::Cancel(target)
    }
}
