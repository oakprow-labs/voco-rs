use std::sync::Arc;

use futures::stream::{self, BoxStream};
use futures::{StreamExt, future::ready};
use voco_core::{
    AudioFrame, CancelTarget, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput,
    MidOutput, Stt, SttEvent, TextKind, Tts, TtsInput, TtsOutput,
};
use voco_wire::MAX_LINE_BYTES;

use crate::launch::Launch;
use crate::options::AdapterOptions;
use crate::run::{self, LongText, Mark, Outgoing};
use crate::wire::{self, Decode};

/// Starts the backend once to read its capabilities from the handshake.
async fn probe<T: Decode>(
    launcher: impl Launch,
    options: &AdapterOptions,
) -> Result<(Arc<dyn Launch>, Capabilities), Error> {
    let launcher: Arc<dyn Launch> = Arc::new(launcher);
    let (connection, capabilities) = run::connect::<T>(&*launcher, options).await?;
    connection.close(options.exit_grace).await;
    Ok((launcher, capabilities))
}

/// An [`Stt`] backend in a child process. Each `run` starts a fresh child.
pub struct AdapterStt {
    launcher: Arc<dyn Launch>,
    options: AdapterOptions,
    capabilities: Capabilities,
}

impl AdapterStt {
    /// Starts the backend once to read its capabilities from the handshake.
    pub async fn start(launcher: impl Launch, options: AdapterOptions) -> Result<Self, Error> {
        let (launcher, capabilities) = probe::<SttEvent>(launcher, &options).await?;
        Ok(Self {
            launcher,
            options,
            capabilities,
        })
    }
}

impl Stt for AdapterStt {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        let input = audio
            .zip(stream::iter(0..))
            .map(|(frame, id)| Outgoing {
                line: wire::audio(id, &frame),
                samples: Some(frame.samples),
                turn: None,
                mark: Mark::Plain,
                long_text: None,
                unsplittable: None,
            })
            .boxed();
        run::run(
            self.launcher.clone(),
            self.options.clone(),
            input,
            false,
            cancel,
        )
    }
}

/// A [`Tts`] backend in a child process. Each `run` starts a fresh child.
pub struct AdapterTts {
    launcher: Arc<dyn Launch>,
    options: AdapterOptions,
    capabilities: Capabilities,
}

impl AdapterTts {
    /// Starts the backend once to read its capabilities from the handshake.
    pub async fn start(launcher: impl Launch, options: AdapterOptions) -> Result<Self, Error> {
        let (launcher, capabilities) = probe::<TtsOutput>(launcher, &options).await?;
        Ok(Self {
            launcher,
            options,
            capabilities,
        })
    }
}

fn tts_message(event: Event<TtsInput>) -> Option<Outgoing> {
    let mut long_text = None;
    let (line, turn, mark) = match &event.kind {
        TtsInput::Text { delta } => {
            let line = wire::text(event.turn_id, event.seq, delta);
            if line.len() > MAX_LINE_BYTES {
                long_text = Some(LongText {
                    turn: event.turn_id,
                    seq: event.seq,
                    delta: delta.clone(),
                });
            }
            (line, event.turn_id, Mark::Plain)
        }
        TtsInput::Flush => (
            wire::flush(event.turn_id, event.seq),
            event.turn_id,
            Mark::Flush,
        ),
        TtsInput::Cancel { turn_id } => (wire::cancel(Some(*turn_id)), *turn_id, Mark::Cancel),
        _ => return None,
    };
    Some(Outgoing {
        line,
        samples: None,
        turn: Some(turn),
        mark,
        long_text,
        unsplittable: None,
    })
}

impl Tts for AdapterTts {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        let input = input.filter_map(|event| ready(tts_message(event))).boxed();
        run::run(
            self.launcher.clone(),
            self.options.clone(),
            input,
            true,
            cancel,
        )
    }
}

/// A [`Mid`] backend in a child process. Each `run` starts a fresh child.
///
/// Any [`MidInput::Cancel`] ends the run after its `cancel` message, as the
/// request to stop a turn or a speculation, like the in-process Mids.
pub struct AdapterMid {
    launcher: Arc<dyn Launch>,
    options: AdapterOptions,
    capabilities: Capabilities,
}

impl AdapterMid {
    /// Starts the backend once to read its capabilities from the handshake.
    pub async fn start(launcher: impl Launch, options: AdapterOptions) -> Result<Self, Error> {
        let (launcher, capabilities) = probe::<MidOutput>(launcher, &options).await?;
        Ok(Self {
            launcher,
            options,
            capabilities,
        })
    }
}

fn mid_message(event: Event<MidInput>, next_audio: &mut u64) -> Option<Outgoing> {
    let (turn_id, seq) = (event.turn_id, event.seq);
    let mut unsplittable = None;
    let (line, samples, turn, mark) = match event.kind {
        MidInput::UserText {
            kind,
            text,
            speculative,
        } => {
            let partial = match kind {
                TextKind::Partial => true,
                TextKind::Final => false,
                _ => return None,
            };
            unsplittable = Some("user_text");
            (
                wire::user_text(turn_id, seq, partial, &text, speculative),
                None,
                turn_id,
                Mark::Plain,
            )
        }
        MidInput::UserAudio { frame } => {
            let line = wire::user_audio(turn_id, seq, *next_audio, &frame);
            *next_audio += 1;
            (line, Some(frame.samples), turn_id, Mark::Plain)
        }
        MidInput::Interrupted { heard_text } => {
            unsplittable = Some("interrupted");
            (
                wire::interrupted(turn_id, seq, &heard_text),
                None,
                turn_id,
                Mark::Plain,
            )
        }
        MidInput::ToolResult(result) => {
            unsplittable = Some("tool_result");
            (
                wire::tool_result(turn_id, seq, &result),
                None,
                turn_id,
                Mark::Plain,
            )
        }
        MidInput::Cancel(CancelTarget::Turn(turn)) => {
            (wire::cancel(Some(turn)), None, turn, Mark::Cancel)
        }
        MidInput::Cancel(CancelTarget::Spec(spec)) => {
            (wire::cancel_spec(spec), None, turn_id, Mark::Cancel)
        }
        _ => return None,
    };
    Some(Outgoing {
        line,
        samples,
        turn: Some(turn),
        mark,
        long_text: None,
        unsplittable,
    })
}

impl Mid for AdapterMid {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let mut next_audio = 0;
        let input = input
            .filter_map(move |event| ready(mid_message(event, &mut next_audio)))
            .boxed();
        run::run(
            self.launcher.clone(),
            self.options.clone(),
            input,
            true,
            cancel,
        )
    }
}
