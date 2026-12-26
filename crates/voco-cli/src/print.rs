use std::io::{self, Write};

use voco_core::TextKind;
use voco_engine::{EngineEvent, EngineStage, TurnOutcome};

/// Writes a talk as it happens: what was said to `out`, a line per speaker, and what went wrong
/// to `err`.
pub(crate) struct Printer<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    /// The agent's line has begun and may go on.
    replying: bool,
}

impl<'a> Printer<'a> {
    pub(crate) fn new(out: &'a mut dyn Write, err: &'a mut dyn Write) -> Self {
        Self {
            out,
            err,
            replying: false,
        }
    }

    /// Fails if what was said cannot be written.
    pub(crate) fn print(&mut self, event: &EngineEvent) -> io::Result<()> {
        let mut replied = false;
        match event {
            EngineEvent::Transcript {
                kind: TextKind::Final,
                text,
                ..
            } => writeln!(self.out, "you: {}", plain(text))?,
            EngineEvent::AgentText { text, .. } => {
                let text = plain(text);
                if std::mem::replace(&mut self.replying, true) {
                    write!(self.out, "{text}")?;
                } else {
                    write!(self.out, "agent: {}", text.trim_start())?;
                }
            }
            EngineEvent::TurnEnded { .. } => {
                replied = std::mem::take(&mut self.replying);
                if replied {
                    writeln!(self.out)?;
                }
            }
            _ => {}
        }
        if let Some(text) = trouble(event, replied) {
            note(self.err, &text);
        }
        self.out.flush()
    }
}

/// Tells of a problem, which the exit code tells of too.
pub(crate) fn note(err: &mut dyn Write, text: &str) {
    _ = writeln!(err, "voco: {}", plain(text));
}

/// What went wrong, if that is what `event` reports. `replied` says whether the turn that it
/// ends had a reply.
pub(crate) fn trouble(event: &EngineEvent, replied: bool) -> Option<String> {
    match event {
        EngineEvent::TurnEnded { outcome, .. } => problem(outcome, replied),
        EngineEvent::CaptureLost { samples } => {
            Some(format!("{samples} samples of audio were lost"))
        }
        EngineEvent::VadFailed { error } => Some(format!("the voice detector failed: {error}")),
        _ => None,
    }
}

/// Text from a model or a server on one line and without codes that control the terminal.
pub(crate) fn plain(text: &str) -> String {
    text.replace(char::is_control, " ")
}

fn problem(outcome: &TurnOutcome, replied: bool) -> Option<String> {
    match outcome {
        TurnOutcome::Completed if !replied => Some("the reply was empty".into()),
        TurnOutcome::Completed | TurnOutcome::Stopped => None,
        TurnOutcome::NoSpeech => Some("no words were heard".into()),
        TurnOutcome::Failed { stage, error } => {
            Some(format!("the turn failed in {}: {error}", name(*stage)))
        }
        TurnOutcome::TimedOut { stage, limit } => {
            Some(format!("{} took longer than {limit:?}", name(*stage)))
        }
        other => Some(format!("the turn ended without a reply: {other:?}")),
    }
}

fn name(stage: EngineStage) -> &'static str {
    match stage {
        EngineStage::Capture => "the microphone",
        EngineStage::Vad => "the voice detector",
        EngineStage::Stt => "speech-to-text",
        EngineStage::Mid => "the middle",
        EngineStage::Tts => "text-to-speech",
        EngineStage::Playback => "the speaker",
        _ => "the engine",
    }
}
