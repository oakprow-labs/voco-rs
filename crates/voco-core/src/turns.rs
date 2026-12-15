use crate::types::{CancelTarget, CancelToken, Error, Event, SpecId, TurnId};

#[derive(Debug, Default)]
pub struct EventBus {}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit<T>(&mut self, turn_id: TurnId, kind: T) -> Event<T> {
        Event::new(turn_id, 0, kind)
    }
}

#[derive(Debug, Default)]
pub struct TurnGate {}

impl TurnGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&mut self, _target: CancelTarget) -> bool {
        false
    }

    pub fn is_cancelled(&self, _target: CancelTarget) -> bool {
        false
    }

    pub fn admit<T>(&mut self, _event: &Event<T>) -> bool {
        true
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
        }
    }

    pub fn state(&self) -> TurnState {
        TurnState::Listening
    }

    pub fn current_turn(&self) -> Option<TurnId> {
        None
    }

    pub fn handle(&mut self, _signal: TurnSignal) -> Result<Vec<TurnAction>, Error> {
        Err(Error::InvalidTransition("unimplemented".into()))
    }

    pub fn admit<T>(&mut self, event: &Event<T>) -> bool {
        self.gate.admit(event)
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.token.clone()
    }
}
