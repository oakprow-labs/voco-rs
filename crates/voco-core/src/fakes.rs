use std::future::ready;
use std::sync::{Arc, Mutex, PoisonError};

use futures::StreamExt;
use futures::stream::{self, BoxStream};

use crate::types::{
    AudioFrame, CancelToken, Capabilities, Event, EventStream, Mid, MidInput, MidOutput, Stt,
    SttEvent, TextKind, Tts, TtsInput, TtsOutput, TurnId, Usage,
};

const TTS_SAMPLE_RATE: u32 = 16_000;
const TTS_SAMPLES_PER_BYTE: usize = 16;

pub struct ScriptedStt {
    turn_id: TurnId,
    script: Vec<SttEvent>,
}

impl ScriptedStt {
    pub fn new(turn_id: TurnId, script: Vec<SttEvent>) -> Self {
        Self { turn_id, script }
    }
}

impl Stt for ScriptedStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().takes_audio(true).emits_text(true)
    }

    fn run(
        &self,
        _audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        let turn_id = self.turn_id;
        stream::iter(self.script.clone().into_iter().zip(0..))
            .take_while(move |_| ready(!cancel.is_cancelled()))
            .map(move |(kind, seq)| Ok(Event::new(turn_id, seq, kind)))
            .boxed()
    }
}

fn run_mid(
    input: BoxStream<'static, Event<MidInput>>,
    cancel: CancelToken,
    mut handle: impl FnMut(Option<MidInput>) -> Vec<MidOutput> + Send + 'static,
) -> EventStream<MidOutput> {
    let mut turn_id = TurnId(0);
    let mut seq = 0;
    input
        .map(Some)
        .chain(stream::once(ready(None)))
        .flat_map(move |item| {
            if let Some(event) = &item {
                turn_id = event.turn_id;
            }
            let events: Vec<_> = handle(item.map(|event| event.kind))
                .into_iter()
                .map(|kind| {
                    seq += 1;
                    Ok(Event::new(turn_id, seq - 1, kind))
                })
                .collect();
            stream::iter(events)
        })
        .take_while(move |_| ready(!cancel.is_cancelled()))
        .boxed()
}

fn done() -> MidOutput {
    MidOutput::Done {
        usage: Usage::default(),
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
        Capabilities::default().takes_text(true).emits_text(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        run_mid(input, cancel, |item| match item {
            Some(MidInput::UserText {
                kind: TextKind::Final,
                text,
                ..
            }) => vec![
                MidOutput::TextDelta {
                    text: format!("echo: {text}"),
                },
                done(),
            ],
            _ => vec![],
        })
    }
}

type Reply = dyn Fn(&str) -> Vec<String> + Send + Sync;

pub struct ScriptedMid {
    reply: Arc<Reply>,
    requests: Arc<Mutex<Vec<MidInput>>>,
}

impl ScriptedMid {
    pub fn new(reply: impl Fn(&str) -> Vec<String> + Send + Sync + 'static) -> Self {
        Self {
            reply: Arc::new(reply),
            requests: Arc::default(),
        }
    }

    pub fn requests(&self) -> Vec<MidInput> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Mid for ScriptedMid {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_text(true)
            .emits_text(true)
            .can_speculate(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let reply = Arc::clone(&self.reply);
        let requests = Arc::clone(&self.requests);
        run_mid(input, cancel, move |item| {
            let Some(item) = item else {
                return vec![];
            };
            requests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(item.clone());
            match item {
                MidInput::UserText {
                    kind: TextKind::Final,
                    text,
                    ..
                }
                | MidInput::UserText {
                    kind: TextKind::Partial,
                    text,
                    speculative: true,
                } => {
                    let deltas = reply(&text);
                    let tokens = deltas.len() as u64;
                    deltas
                        .into_iter()
                        .map(|text| MidOutput::TextDelta { text })
                        .chain([MidOutput::Done {
                            usage: Usage::new(0, tokens),
                        }])
                        .collect()
                }
                _ => vec![],
            }
        })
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
        Capabilities::default().takes_audio(true).emits_audio(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        run_mid(input, cancel, |item| match item {
            Some(MidInput::UserAudio { frame }) => vec![MidOutput::AudioFrame { frame }],
            Some(_) => vec![],
            None => vec![done()],
        })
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
        Capabilities::default().takes_text(true).emits_audio(true)
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        let mut offset = 0;
        let mut seq = 0;
        input
            .take_while(move |_| ready(!cancel.is_cancelled()))
            .scan(false, |cancelled, event| {
                *cancelled |= matches!(event.kind, TtsInput::Cancel { .. });
                ready((!*cancelled).then_some(event))
            })
            .filter_map(move |event| {
                let kind = match event.kind {
                    TtsInput::Text { delta } => {
                        let range = offset..offset + delta.len();
                        offset = range.end;
                        TtsOutput::Audio {
                            frame: AudioFrame {
                                samples: vec![0.0; delta.len() * TTS_SAMPLES_PER_BYTE],
                                sample_rate: TTS_SAMPLE_RATE,
                            },
                            covers_text_range: range,
                        }
                    }
                    TtsInput::Flush => TtsOutput::Done,
                    _ => return ready(None),
                };
                seq += 1;
                ready(Some(Ok(Event::new(event.turn_id, seq - 1, kind))))
            })
            .boxed()
    }
}
