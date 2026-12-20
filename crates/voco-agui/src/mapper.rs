use std::collections::{HashSet, VecDeque};

use voco_core::{Event, MidOutput, PlayedUpTo, SttEvent, ToolCall, TtsOutput, TurnId, Usage};

use crate::{AguiEvent, CustomEvent, RunOutcome, TextRole, TokenUsage, Transcript};

const MID_ERROR_CODE: &str = "mid_error";

/// How many closed turns the mapper remembers, so that memory stays bounded however long the session runs.
const CLOSED_TURNS_KEPT: usize = 1024;

#[derive(Debug)]
struct Run {
    turn: TurnId,
    text_open: bool,
    text_started: bool,
    mid_done: bool,
    tts_done: bool,
    usage: Option<TokenUsage>,
}

/// Turns the events of a voice conversation into [`AguiEvent`]s, one run per turn.
///
/// A run starts on the first event of a turn and ends when the turn finishes, is cancelled, fails, or is replaced by a later turn. Events for a turn that has already ended are dropped, for the 1024 most recently ended turns; a late event of a turn that ended before them starts a run again.
#[derive(Debug)]
pub struct AguiMapper {
    thread_id: String,
    run: Option<Run>,
    closed: HashSet<TurnId>,
    closed_order: VecDeque<TurnId>,
}

impl AguiMapper {
    /// A mapper for the conversation thread `thread_id`.
    pub fn new(thread_id: impl Into<String>) -> Self {
        Self {
            thread_id: thread_id.into(),
            run: None,
            closed: HashSet::new(),
            closed_order: VecDeque::new(),
        }
    }

    /// The thread id given to [`AguiMapper::new`].
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// Starts the run for `turn` ahead of any event, so that the run begins before the first one arrives. Returns the events to emit, which are empty if the turn has already ended or its run is open.
    pub fn start_turn(&mut self, turn: TurnId) -> Vec<AguiEvent> {
        let mut out = Vec::new();
        self.enter(turn, &mut out);
        out
    }

    /// Maps one event from the mid and returns the events to emit.
    ///
    /// Text deltas open and extend a text message, a tool call becomes a start, an arguments and an end event, and [`MidOutput::Done`] closes the text and records the usage. [`MidOutput::Error`] ends the run with a run error.
    pub fn mid(&mut self, event: &Event<MidOutput>) -> Vec<AguiEvent> {
        let mut out = Vec::new();
        if !self.enter(event.turn_id, &mut out) {
            return out;
        }
        match &event.kind {
            MidOutput::TextDelta { text } => self.text(text, &mut out),
            MidOutput::ToolCall(call) => self.tool_call(call, &mut out),
            MidOutput::Done { usage } => {
                self.close_text(&mut out);
                if let Some(run) = &mut self.run {
                    run.mid_done = true;
                    run.usage = token_usage(*usage);
                }
                self.finish_if_done(&mut out);
            }
            MidOutput::Error { message } => {
                if let Some(run) = self.run.take() {
                    self.close(run.turn);
                }
                out.push(AguiEvent::RunError {
                    message: message.clone(),
                    code: Some(MID_ERROR_CODE.to_owned()),
                });
            }
            _ => {}
        }
        out
    }

    /// Maps one event from the text to speech stage and returns the events to emit. Its [`TtsOutput::Done`] marks the speech as finished; the run ends once the mid is done as well.
    pub fn tts(&mut self, event: &Event<TtsOutput>) -> Vec<AguiEvent> {
        let mut out = Vec::new();
        if !self.enter(event.turn_id, &mut out) {
            return out;
        }
        if let TtsOutput::Done = event.kind {
            if let Some(run) = &mut self.run {
                run.tts_done = true;
            }
            self.finish_if_done(&mut out);
        }
        out
    }

    /// Maps one event from the speech to text stage and returns the events to emit. A non-empty final transcript becomes a transcript custom event; other events and empty transcripts produce nothing.
    pub fn stt(&mut self, event: &Event<SttEvent>) -> Vec<AguiEvent> {
        let mut out = Vec::new();
        let SttEvent::Final { text, .. } = &event.kind else {
            return out;
        };
        if text.is_empty() || !self.enter(event.turn_id, &mut out) {
            return out;
        }
        out.push(AguiEvent::Custom(CustomEvent::Transcript(Transcript::new(
            text.clone(),
            true,
            event.turn_id.0,
        ))));
        out
    }

    /// Maps a report of how far playback of `turn` has reached.
    pub fn playback(&mut self, _turn: TurnId, _played: PlayedUpTo) -> Vec<AguiEvent> {
        Vec::new()
    }

    /// Ends the run of `turn` as successful and returns the closing events. Returns nothing if `turn` is not the open run.
    pub fn finish_turn(&mut self, turn: TurnId) -> Vec<AguiEvent> {
        self.end(turn, RunOutcome::Success)
    }

    /// Ends the run of `turn` as cancelled and returns the closing events. Returns nothing if `turn` is not the open run.
    pub fn cancel_turn(&mut self, turn: TurnId) -> Vec<AguiEvent> {
        self.end(turn, RunOutcome::Cancelled)
    }

    fn close(&mut self, turn: TurnId) {
        if !self.closed.insert(turn) {
            return;
        }
        self.closed_order.push_back(turn);
        if self.closed_order.len() > CLOSED_TURNS_KEPT
            && let Some(oldest) = self.closed_order.pop_front()
        {
            self.closed.remove(&oldest);
        }
    }

    fn enter(&mut self, turn: TurnId, out: &mut Vec<AguiEvent>) -> bool {
        if self.closed.contains(&turn) {
            return false;
        }
        if let Some(run) = &self.run {
            if run.turn == turn {
                return true;
            }
            let previous = run.turn;
            out.extend(self.end(previous, RunOutcome::Cancelled));
        }
        self.run = Some(Run {
            turn,
            text_open: false,
            text_started: false,
            mid_done: false,
            tts_done: false,
            usage: None,
        });
        out.push(AguiEvent::RunStarted {
            thread_id: self.thread_id.clone(),
            run_id: run_id(turn),
        });
        true
    }

    fn text(&mut self, text: &str, out: &mut Vec<AguiEvent>) {
        let Some(run) = &mut self.run else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let message_id = message_id(run.turn);
        if !run.text_open {
            run.text_open = true;
            run.text_started = true;
            out.push(AguiEvent::TextMessageStart {
                message_id: message_id.clone(),
                role: Some(TextRole::Assistant),
            });
        }
        out.push(AguiEvent::TextMessageContent {
            message_id,
            delta: text.to_owned(),
        });
    }

    fn tool_call(&self, call: &ToolCall, out: &mut Vec<AguiEvent>) {
        let Some(run) = &self.run else {
            return;
        };
        out.push(AguiEvent::ToolCallStart {
            tool_call_id: call.id.clone(),
            tool_call_name: call.name.clone(),
            parent_message_id: run.text_started.then(|| message_id(run.turn)),
        });
        if !call.arguments.is_empty() {
            out.push(AguiEvent::ToolCallArgs {
                tool_call_id: call.id.clone(),
                delta: call.arguments.clone(),
            });
        }
        out.push(AguiEvent::ToolCallEnd {
            tool_call_id: call.id.clone(),
        });
    }

    fn close_text(&mut self, out: &mut Vec<AguiEvent>) {
        if let Some(run) = &mut self.run
            && run.text_open
        {
            run.text_open = false;
            out.push(AguiEvent::TextMessageEnd {
                message_id: message_id(run.turn),
            });
        }
    }

    fn finish_if_done(&mut self, out: &mut Vec<AguiEvent>) {
        if let Some(run) = &self.run
            && run.mid_done
            && run.tts_done
        {
            let turn = run.turn;
            out.extend(self.end(turn, RunOutcome::Success));
        }
    }

    fn end(&mut self, turn: TurnId, outcome: RunOutcome) -> Vec<AguiEvent> {
        let mut out = Vec::new();
        if self.run.as_ref().is_none_or(|run| run.turn != turn) {
            return out;
        }
        self.close_text(&mut out);
        if let Some(run) = self.run.take() {
            self.close(turn);
            out.push(AguiEvent::RunFinished {
                thread_id: self.thread_id.clone(),
                run_id: run_id(turn),
                outcome: Some(outcome),
                usage: run.usage.map(|usage| vec![usage]),
            });
        }
        out
    }
}

fn run_id(turn: TurnId) -> String {
    format!("turn-{}", turn.0)
}

fn message_id(turn: TurnId) -> String {
    format!("turn-{}-text", turn.0)
}

fn token_usage(usage: Usage) -> Option<TokenUsage> {
    (usage.input_tokens != 0 || usage.output_tokens != 0)
        .then(|| TokenUsage::new(usage.input_tokens, usage.output_tokens))
}
