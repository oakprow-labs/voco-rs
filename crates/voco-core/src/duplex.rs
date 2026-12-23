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

/// What the caller must do after a [`Conversation`] call. Every field is empty or `None` when there is nothing to do, and a step is the sum of everything the call decided, so check all of them. It is the only output of the conversation: the caller carries out the actions, sends the inputs and plays the audio.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ConversationStep {
    /// Actions from the turn state machine to carry out in order: start a turn, start or cancel a speculation, pause, resume or flush playback.
    pub actions: Vec<TurnAction>,
    /// Requests to send to the mid: the final transcript from `end_of_turn` when no speculation is promoted, or `Interrupted` with the heard text when an interruption is confirmed.
    pub mid_input: Vec<MidInput>,
    /// How the overlap was classified, set only by the call that decided it.
    pub overlap: Option<OverlapClass>,
    /// A speculation that started: send the request to the mid, and route its output to [`Conversation::speculation_output`] under this id.
    pub speculation: Option<(SpecId, MidInput)>,
    /// The speculation promoted at end of turn. Its output now feeds TTS.
    pub promoted: Option<SpecId>,
    /// Text to send to TTS now, from a promoted speculation.
    pub tts_input: Vec<TtsInput>,
}

/// The state of one conversation between a user and an agent, and the single entry point for running it: turn taking ([`TurnManager`]), which agent audio may play, what the user heard, the history, overlap handling and optional speculation.
///
/// The caller feeds in events (speech-to-text events, mid and TTS output, playback position) and gets a [`ConversationStep`] back saying what to do. It does no I/O and has no clock: times are passed in, as a `Duration` for speculation methods and as milliseconds since the pause for [`overlap`](Self::overlap). Methods that do not fit the current state return `Error::InvalidTransition`, except where noted that they ignore the call. `Conversation::default()` equals [`new`](Self::new).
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
    /// Creates a conversation in `Listening`, with default overlap settings and no speculation.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a conversation like [`new`](Self::new) but classifying overlaps with `config`.
    pub fn with_overlap_config(config: OverlapConfig) -> Self {
        Self {
            classifier: OverlapClassifier::new(config),
            ..Self::default()
        }
    }

    /// Turns on speculation with `config` for a mid with the capabilities `mid`. It takes effect only if the config is enabled and `mid.can_speculate` is set. Replaces any earlier speculation settings. `speculative_tts` is switched off here: the conversation does not route a private TTS request yet, so use [`Speculator`] directly for it.
    pub fn with_speculation(mut self, config: SpeculationConfig, mid: &Capabilities) -> Self {
        self.speculator = Some(Speculator::new(config.speculative_tts(false), mid));
        self
    }

    /// The speculation settings, or `None` if [`with_speculation`](Self::with_speculation) was not called.
    pub fn speculation_config(&self) -> Option<&SpeculationConfig> {
        self.speculator.as_ref().map(Speculator::config)
    }

    /// The speculation counters, all zero if speculation was not set up.
    pub fn speculation_stats(&self) -> SpeculationStats {
        self.speculator
            .as_ref()
            .map_or_else(SpeculationStats::default, Speculator::stats)
    }

    /// Drops any speculation in progress without a final transcript.
    pub(crate) fn abandon_speculation(&mut self) {
        if let Some(speculator) = self.speculator.as_mut() {
            speculator.abandon();
        }
    }

    /// Feeds one speech-to-text event seen at time `at`.
    ///
    /// In `Listening`, `SpeechStarted` starts the user's turn. Events while no user turn is active are ignored and return an empty step. During a user turn the event goes to the speculator, and what it asks for is carried out: a discard returns to `UserSpeaking` and a start moves to `Speculating`, with the request in the step's `speculation`. `at` must not go backwards. Errors come from the turn state machine.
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

    /// Lets time pass without an event, so a silence can ripen into a speculation (see [`Speculator::tick`]). Ignored, with an empty step, when no user turn is active.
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

    /// The user's turn ended at `at` with the confirmed `final_text`. Records the text in the history and moves the turn on, then either promotes the speculation, setting `promoted` and `tts_input`, or restarts, putting the final request in `mid_input` and the cancel of a discarded speculation in `actions`.
    ///
    /// Returns `Error::InvalidTransition`, with nothing changed, unless a user turn is active.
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

    /// Routes one output of the mid for speculation `spec_id` and returns the TTS input it yields: nothing while buffering, text once promoted. The text is also added to what the agent is saying, for the heard text. Output for a speculation that is neither running nor promoted is ignored. Errors are those of [`Speculator::mid_output`]; an error or a non-text output ends the promotion.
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

    /// The settings used to classify overlaps.
    pub fn overlap_config(&self) -> &OverlapConfig {
        self.classifier.config()
    }

    /// How many overlaps of each class have been decided so far.
    pub fn overlap_counts(&self) -> OverlapCounts {
        self.counts
    }

    /// Feeds one observation of the user's sound at `at_ms`, in milliseconds since playback was paused, while the agent is paused. Ignored, with an empty step, in any other state.
    ///
    /// Once the classifier can tell, the step has `overlap` set and the signal is applied: a noise or backchannel resumes playback, an interruption cancels the agent's turn and its `mid_input` carries the heard text. Until it can tell, the step is empty and playback stays paused. Each decided overlap is counted in [`overlap_counts`](Self::overlap_counts).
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

    /// The current turn state.
    pub fn state(&self) -> TurnState {
        self.manager.state()
    }

    /// The turn in progress, if any.
    pub fn current_turn(&self) -> Option<TurnId> {
        self.manager.current_turn()
    }

    /// A token that reports whether the current turn has been cancelled, for tasks working for it.
    pub fn cancel_token(&self) -> CancelToken {
        self.manager.cancel_token()
    }

    /// What the conversation says so far: user turns, and agent turns cut at what the user heard.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// The agent text that the user has heard so far: the text covered by audio up to the position given to [`played_up_to`](Self::played_up_to). Empty before any playback is reported.
    pub fn heard_text(&self) -> &str {
        self.tracker.heard_text(self.played)
    }

    /// Applies a turn signal directly and returns the actions that follow. The other methods call this for you; use it for signals the conversation does not derive itself, such as `AgentFinished` when playback ends, which adds the agent's text to the history.
    ///
    /// Starting an overlap (`SpeechStarted` while the agent is speaking) begins a fresh overlap measurement. `InterruptionConfirmed` adds the heard part of the agent's text to the history, asks the mid to continue with `Interrupted`, and cancels a promoted speculation that is still streaming. Returns `Error::InvalidTransition` if the signal does not fit the state.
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

    /// Records `text` as what the user said, in the history. Returns `Error::InvalidTransition` unless the user is speaking or a speculation is running.
    pub fn user_text(&mut self, text: &str) -> Result<(), Error> {
        match self.state() {
            TurnState::UserSpeaking | TurnState::Speculating => {
                self.history.push(HistoryEntry::user(text));
                Ok(())
            }
            state => Err(Error::InvalidTransition(format!("user text in {state:?}"))),
        }
    }

    /// Adds a delta of the agent's text to what it is saying, for the heard text and the history. Returns `Error::InvalidTransition` unless the agent has the turn.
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

    /// Offers one TTS output event and returns whether its audio should be played. Returns `false` when the agent has no turn, the event is for another turn, or it was cancelled. An audio frame is recorded against the text it covers, which can fail with the error of the chunk tracker. Other events pass through the gate and return `false`.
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

    /// Reports how far playback has reached for `turn`. The position only moves forward, and a report for a turn that is not the agent's current one is ignored.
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
