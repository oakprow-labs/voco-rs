use crate::history::{HeardTextTracker, History, HistoryEntry, PlayedUpTo};
use crate::overlap::{
    OverlapClass, OverlapClassifier, OverlapConfig, OverlapCounts, OverlapInput, OverlapTracker,
};
use crate::turns::{TurnAction, TurnGate, TurnManager, TurnSignal, TurnState};
use crate::types::{CancelToken, Error, Event, MidInput, TtsOutput, TurnId};

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ConversationStep {
    pub actions: Vec<TurnAction>,
    pub mid_input: Vec<MidInput>,
    pub overlap: Option<OverlapClass>,
}

#[derive(Debug, Default)]
pub struct Conversation {
    manager: TurnManager,
    tts_gate: TurnGate,
    tracker: HeardTextTracker,
    history: History,
    played: PlayedUpTo,
    classifier: OverlapClassifier,
    overlap: OverlapTracker,
    counts: OverlapCounts,
}

impl Conversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_overlap_config(config: OverlapConfig) -> Self {
        Self {
            classifier: OverlapClassifier::new(config),
            ..Self::default()
        }
    }

    pub fn overlap_config(&self) -> &OverlapConfig {
        self.classifier.config()
    }

    pub fn overlap_counts(&self) -> OverlapCounts {
        self.counts
    }

    pub fn overlap(&mut self, at_ms: u64, input: OverlapInput) -> Result<ConversationStep, Error> {
        if self.state() != TurnState::AgentPaused {
            return Ok(ConversationStep::default());
        }
        self.overlap.observe(at_ms, input);
        let Some(class) = self.overlap.classify(&self.classifier) else {
            return Ok(ConversationStep::default());
        };
        let signal = match class {
            OverlapClass::Interruption => TurnSignal::InterruptionConfirmed,
            _ => TurnSignal::BackchannelOrNoise,
        };
        let mut step = self.handle(signal)?;
        match class {
            OverlapClass::Noise => self.counts.noise += 1,
            OverlapClass::Backchannel => self.counts.backchannel += 1,
            OverlapClass::Interruption => self.counts.interruption += 1,
        }
        step.overlap = Some(class);
        Ok(step)
    }

    pub fn state(&self) -> TurnState {
        self.manager.state()
    }

    pub fn current_turn(&self) -> Option<TurnId> {
        self.manager.current_turn()
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.manager.cancel_token()
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn heard_text(&self) -> &str {
        self.tracker.heard_text(self.played)
    }

    pub fn handle(&mut self, signal: TurnSignal) -> Result<ConversationStep, Error> {
        let heard = self.heard_text().to_owned();
        let pausing =
            signal == TurnSignal::SpeechStarted && self.state() == TurnState::AgentSpeaking;
        let actions = self.manager.handle(signal)?;
        if pausing {
            self.overlap = OverlapTracker::start(self.classifier.config().min_speech_ms());
        }
        let mut mid_input = Vec::new();
        match signal {
            TurnSignal::AgentFinished => {
                if !self.tracker.text().is_empty() {
                    self.history.push(HistoryEntry::agent(self.tracker.text()));
                }
            }
            TurnSignal::InterruptionConfirmed => {
                if !heard.is_empty() {
                    self.history
                        .push(HistoryEntry::interrupted_agent(heard.as_str()));
                }
                mid_input.push(MidInput::Interrupted { heard_text: heard });
            }
            _ => {}
        }
        for action in &actions {
            match action {
                TurnAction::Cancel(target) => {
                    self.tts_gate.cancel(*target);
                }
                TurnAction::StartTurn(_) => self.reset_playback(),
                _ => {}
            }
        }
        if signal == TurnSignal::AgentFinished {
            self.reset_playback();
        }
        Ok(ConversationStep {
            actions,
            mid_input,
            overlap: None,
        })
    }

    pub fn user_text(&mut self, text: &str) -> Result<(), Error> {
        match self.state() {
            TurnState::UserSpeaking | TurnState::Speculating => {
                self.history.push(HistoryEntry::user(text));
                Ok(())
            }
            state => Err(Error::InvalidTransition(format!("user text in {state:?}"))),
        }
    }

    pub fn agent_text(&mut self, delta: &str) -> Result<(), Error> {
        if self.agent_has_turn() {
            self.tracker.push_text(delta);
            Ok(())
        } else {
            Err(Error::InvalidTransition(format!(
                "agent text in {:?}",
                self.state()
            )))
        }
    }

    pub fn agent_audio(&mut self, event: &Event<TtsOutput>) -> Result<bool, Error> {
        if !self.agent_has_turn() || self.current_turn() != Some(event.turn_id) {
            return Ok(false);
        }
        if !self.tts_gate.would_admit(event) {
            return Ok(false);
        }
        let play = match &event.kind {
            TtsOutput::Audio {
                frame,
                covers_text_range,
            } => {
                self.tracker
                    .push_audio(frame.samples.len(), covers_text_range.clone())?;
                true
            }
            _ => false,
        };
        self.tts_gate.admit(event);
        Ok(play)
    }

    pub fn played_up_to(&mut self, played: PlayedUpTo) {
        if self.agent_has_turn() {
            self.played = self.played.max(played);
        }
    }

    fn agent_has_turn(&self) -> bool {
        matches!(
            self.state(),
            TurnState::AgentSpeaking | TurnState::AgentPaused
        )
    }

    fn reset_playback(&mut self) {
        self.tracker.clear();
        self.played = PlayedUpTo(0);
    }
}
