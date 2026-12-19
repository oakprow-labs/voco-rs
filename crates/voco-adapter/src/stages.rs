use std::sync::Arc;

use futures::stream::{self, BoxStream};
use futures::{StreamExt, future::ready};
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput,
    Stt, SttEvent, Tts, TtsInput, TtsOutput,
};

use crate::launch::Launch;
use crate::options::AdapterOptions;
use crate::run::{self, Mark, Outgoing};
use crate::wire;

/// An [`Stt`] backend in a child process. Each `run` starts a fresh child.
pub struct AdapterStt {
    launcher: Arc<dyn Launch>,
    options: AdapterOptions,
    capabilities: Capabilities,
}

impl AdapterStt {
    /// Starts the backend once to read its capabilities from the handshake.
    pub async fn start(launcher: impl Launch, options: AdapterOptions) -> Result<Self, Error> {
        let launcher: Arc<dyn Launch> = Arc::new(launcher);
        let (connection, capabilities) = run::connect::<SttEvent>(&*launcher, &options).await?;
        connection.close(options.exit_grace).await;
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
        let launcher: Arc<dyn Launch> = Arc::new(launcher);
        let (connection, capabilities) = run::connect::<TtsOutput>(&*launcher, &options).await?;
        connection.close(options.exit_grace).await;
        Ok(Self {
            launcher,
            options,
            capabilities,
        })
    }
}

fn tts_message(event: Event<TtsInput>) -> Option<Outgoing> {
    let (line, turn, mark) = match &event.kind {
        TtsInput::Text { delta } => (
            wire::text(event.turn_id, event.seq, delta),
            event.turn_id,
            Mark::Plain,
        ),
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
pub struct AdapterMid {
    capabilities: Capabilities,
}

impl AdapterMid {
    /// Starts the backend once to read its capabilities from the handshake.
    pub async fn start(_launcher: impl Launch, _options: AdapterOptions) -> Result<Self, Error> {
        Err(Error::Backend("adapter: Mid is not implemented".into()))
    }
}

impl Mid for AdapterMid {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        stream::empty().boxed()
    }
}
