use std::time::Duration;

use crate::history::{HeardTextTracker, History, HistoryEntry, PlayedUpTo};
use crate::overlap::{
    OverlapClass, OverlapClassifier, OverlapConfig, OverlapCounts, OverlapInput, OverlapTracker,
};
use crate::speculation::{
    SpeculationAction, SpeculationConfig, SpeculationOutcome, SpeculationStats, Speculator,
};
use crate::turns::{TurnAction, TurnGate, TurnManager, TurnSignal, TurnState};
use crate::types::{
    CancelTarget, CancelToken, Capabilities, Error, Event, MidInput, MidOutput, SpecId, SttEvent,
    TextKind, TtsInput, TtsOutput, TurnId,
};

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ConversationStep {
    pub actions: Vec<TurnAction>,
    pub mid_input: Vec<MidInput>,
    pub overlap: Option<OverlapClass>,
    pub speculation: Option<(SpecId, MidInput)>,
    pub promoted: Option<SpecId>,
    pub tts_input: Vec<TtsInput>,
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
    speculator: Option<Speculator>,
    promoted: Option<SpecId>,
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

    pub fn with_speculation(mut self, config: SpeculationConfig, mid: &Capabilities) -> Self {
        self.speculator = Some(Speculator::new(config, mid));
        self
    }

    pub fn speculation_config(&self) -> Option<&SpeculationConfig> {
        self.speculator.as_ref().map(Speculator::config)
    }

    pub fn speculation_stats(&self) -> SpeculationStats {
        self.speculator
            .as_ref()
            .map_or_else(SpeculationStats::default, Speculator::stats)
    }

    pub(crate) fn abandon_speculation(&mut self) {
        if let Some(speculator) = self.speculator.as_mut() {
            speculator.abandon();
        }
    }

    pub fn stt_event(&mut self, at: Duration, event: &SttEvent) -> Result<ConversationStep, Error> {
        let mut step = ConversationStep::default();
        if self.state() == TurnState::Listening && *event == SttEvent::SpeechStarted {
            step = self.handle(TurnSignal::SpeechStarted)?;
        }
        if !self.user_has_turn() {
            return Ok(step);
        }
        let actions = match self.speculator.as_mut() {
            Some(speculator) => speculator.observe(at, event),
            None => Vec::new(),
        };
        self.speculate(at, actions, &mut step)?;
        Ok(step)
    }

    pub fn tick(&mut self, at: Duration) -> Result<ConversationStep, Error> {
        let mut step = ConversationStep::default();
        if !self.user_has_turn() {
            return Ok(step);
        }
        let actions = match self.speculator.as_mut() {
            Some(speculator) => speculator.tick(at),
            None => Vec::new(),
        };
        self.speculate(at, actions, &mut step)?;
        Ok(step)
    }

    pub fn end_of_turn(
        &mut self,
        at: Duration,
        final_text: &str,
    ) -> Result<ConversationStep, Error> {
        if !self.user_has_turn() {
            return Err(Error::InvalidTransition(format!(
                "end of turn in {:?}",
                self.state()
            )));
        }
        self.user_text(final_text)?;
        let mut step = self.handle(TurnSignal::EndOfTurn)?;
        let outcome = match self.speculator.as_mut() {
            Some(speculator) => speculator.end_of_turn(at, final_text)?,
            None => SpeculationOutcome::Restart {
                cancel: None,
                input: MidInput::UserText {
                    kind: TextKind::Final,
                    text: final_text.to_owned(),
                    speculative: false,
                },
            },
        };
        match outcome {
            SpeculationOutcome::Promote { spec_id, tts } => {
                if !tts.contains(&TtsInput::Flush) {
                    self.promoted = Some(spec_id);
                }
                self.record_agent_text(&tts);
                step.promoted = Some(spec_id);
                step.tts_input = tts;
            }
            SpeculationOutcome::Restart { cancel, input } => {
                if let Some(id) = cancel {
                    step.actions.push(self.cancel_spec(id));
                }
                step.mid_input.push(input);
            }
        }
        Ok(step)
    }

    pub fn speculation_output(
        &mut self,
        spec_id: SpecId,
        output: &MidOutput,
    ) -> Result<Vec<TtsInput>, Error> {
        let promoted = self.promoted == Some(spec_id);
        let Some(speculator) = self.speculator.as_mut() else {
            return Ok(Vec::new());
        };
        if !promoted && speculator.in_flight() != Some(spec_id) {
            return Ok(Vec::new());
        }
        let result = speculator.mid_output(spec_id, output);
        if promoted && (result.is_err() || !matches!(output, MidOutput::TextDelta { .. })) {
            self.promoted = None;
        }
        let tts = result?;
        self.record_agent_text(&tts);
        Ok(tts)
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
        let mut actions = actions;
        if signal == TurnSignal::InterruptionConfirmed
            && let Some(id) = self.promoted.take()
        {
            actions.push(self.cancel_spec(id));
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
            ..ConversationStep::default()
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

    pub fn played_up_to(&mut self, turn: TurnId, played: PlayedUpTo) {
        if self.agent_has_turn() && self.current_turn() == Some(turn) {
            self.played = self.played.max(played);
        }
    }

    fn agent_has_turn(&self) -> bool {
        matches!(
            self.state(),
            TurnState::AgentSpeaking | TurnState::AgentPaused
        )
    }

    fn user_has_turn(&self) -> bool {
        matches!(
            self.state(),
            TurnState::UserSpeaking | TurnState::Speculating
        )
    }

    fn speculate(
        &mut self,
        at: Duration,
        actions: Vec<SpeculationAction>,
        step: &mut ConversationStep,
    ) -> Result<(), Error> {
        for action in actions {
            match action {
                SpeculationAction::Discard(_) => {
                    let discarded = self.handle(TurnSignal::SpeechStarted)?;
                    step.actions.extend(discarded.actions);
                }
                SpeculationAction::Start { .. } => {
                    let started = self.manager.handle(TurnSignal::StablePartial)?;
                    for action in &started {
                        if let TurnAction::StartSpeculation(id) = action
                            && let Some(speculator) = self.speculator.as_mut()
                        {
                            step.speculation = Some((*id, speculator.start(at, *id)?));
                        }
                    }
                    step.actions.extend(started);
                }
            }
        }
        Ok(())
    }

    fn cancel_spec(&mut self, id: SpecId) -> TurnAction {
        let target = CancelTarget::Spec(id);
        self.tts_gate.cancel(target);
        TurnAction::Cancel(target)
    }

    fn record_agent_text(&mut self, tts: &[TtsInput]) {
        for input in tts {
            if let TtsInput::Text { delta } = input {
                self.tracker.push_text(delta);
            }
        }
    }

    fn reset_playback(&mut self) {
        self.tracker.clear();
        self.played = PlayedUpTo(0);
    }
}
