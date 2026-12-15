use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use crate::types::{CancelTarget, CancelToken, Error, Event, SpecId, TurnId};

#[derive(Debug, Default)]
pub struct EventBus {
    next_seq: HashMap<TurnId, u64>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit<T>(&mut self, turn_id: TurnId, kind: T) -> Event<T> {
        let next = self.next_seq.entry(turn_id).or_insert(0);
        let seq = *next;
        *next += 1;
        Event::new(turn_id, seq, kind)
    }
}

#[derive(Debug, Default)]
pub struct TurnGate {
    cancelled_turns: HashSet<TurnId>,
    cancelled_specs: HashSet<SpecId>,
    last_seq: HashMap<TurnId, u64>,
}

impl TurnGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&mut self, target: CancelTarget) -> bool {
        match target {
            CancelTarget::Turn(id) => self.cancelled_turns.insert(id),
            CancelTarget::Spec(id) => self.cancelled_specs.insert(id),
        }
    }

    pub fn is_cancelled(&self, target: CancelTarget) -> bool {
        match target {
            CancelTarget::Turn(id) => self.cancelled_turns.contains(&id),
            CancelTarget::Spec(id) => self.cancelled_specs.contains(&id),
        }
    }

    pub fn admit<T>(&mut self, event: &Event<T>) -> bool {
        if self.cancelled_turns.contains(&event.turn_id) {
            return false;
        }
        match self.last_seq.entry(event.turn_id) {
            Entry::Occupied(mut last) if event.seq > *last.get() => {
                last.insert(event.seq);
                true
            }
            Entry::Occupied(_) => false,
            Entry::Vacant(slot) => {
                slot.insert(event.seq);
                true
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnState {
    Listening,
    UserSpeaking,
    Speculating,
    AgentSpeaking,
    AgentPaused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnSignal {
    SpeechStarted,
    StablePartial,
    EndOfTurn,
    AgentFinished,
    BackchannelOrNoise,
    InterruptionConfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnAction {
    StartTurn(TurnId),
    StartSpeculation(SpecId),
    Cancel(CancelTarget),
    PausePlayback,
    ResumePlayback,
    FlushPlayback,
}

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

    pub fn state(&self) -> TurnState {
        self.state
    }

    pub fn current_turn(&self) -> Option<TurnId> {
        (self.state != TurnState::Listening).then_some(self.turn)
    }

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

    pub fn admit<T>(&mut self, event: &Event<T>) -> bool {
        self.gate.admit(event)
    }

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
