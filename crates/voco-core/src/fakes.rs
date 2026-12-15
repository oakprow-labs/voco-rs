use futures::StreamExt;
use futures::stream::{self, BoxStream};

use crate::types::{
    AudioFrame, CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, MidOutput,
    Stt, SttEvent, Tts, TtsInput, TtsOutput, TurnId,
};

fn not_implemented<T: Send + 'static>() -> EventStream<T> {
    stream::once(async { Err(Error::Unsupported("not implemented".into())) }).boxed()
}

pub struct ScriptedStt;

impl ScriptedStt {
    pub fn new(_turn_id: TurnId, _script: Vec<SttEvent>) -> Self {
        Self
    }
}

impl Stt for ScriptedStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn run(
        &self,
        _audio: BoxStream<'static, AudioFrame>,
        _cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        not_implemented()
    }
}

pub struct EchoMid;

impl EchoMid {
    pub fn new() -> Self {
        Self
    }
}

impl Default for EchoMid {
    fn default() -> Self {
        Self::new()
    }
}

impl Mid for EchoMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        not_implemented()
    }
}

pub struct LoopbackAudioMid;

impl LoopbackAudioMid {
    pub fn new() -> Self {
        Self
    }
}

impl Default for LoopbackAudioMid {
    fn default() -> Self {
        Self::new()
    }
}

impl Mid for LoopbackAudioMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn run(
        &self,
        _input: BoxStream<'static, Event<MidInput>>,
        _cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        not_implemented()
    }
}

pub struct ScriptedTts;

impl ScriptedTts {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ScriptedTts {
    fn default() -> Self {
        Self::new()
    }
}

impl Tts for ScriptedTts {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn run(
        &self,
        _input: BoxStream<'static, Event<TtsInput>>,
        _cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        not_implemented()
    }
}
