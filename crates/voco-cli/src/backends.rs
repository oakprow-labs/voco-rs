use std::future::ready;
use std::io::Write;
use std::sync::Arc;

use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt};
use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_core::{
    AudioFrame, CancelToken, Capabilities, EchoMid, Event, EventStream, ScriptedTts, Stt, SttEvent,
    Tts, TtsInput, TtsOutput, TurnId,
};

use crate::{CliError, Middle, Stages, TalkOptions};

/// Builds the stages that `options` ask for, and says on `err` which are stand-ins.
pub(crate) fn build(options: &TalkOptions, err: &mut dyn Write) -> Result<Stages, CliError> {
    let missing = if options.stt_dir.is_some() {
        Some("--stt-dir")
    } else if options.tts_dir.is_some() {
        Some("--tts-dir")
    } else if options.middle != Middle::Echo {
        Some("--llm-url")
    } else {
        None
    };
    if let Some(flag) = missing {
        return Err(CliError::Usage(format!(
            "{flag} does not work in this version yet, only --mid echo does"
        )));
    }
    _ = writeln!(
        err,
        "voco: the speech models are stand-ins: they tell how long you spoke and answer with a tone"
    );
    Ok(Stages::new(
        Arc::new(DurationStt),
        Arc::new(EchoMid::new()),
        Arc::new(ToneTts),
    ))
}

/// Stands in for speech-to-text: its words are how much audio it was given.
struct DurationStt;

impl Stt for DurationStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![CAPTURE_SAMPLE_RATE])
    }

    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        audio
            .fold(0, |samples, frame| ready(samples + frame.samples.len()))
            .map(|samples| {
                let seconds = samples as f64 / f64::from(CAPTURE_SAMPLE_RATE);
                let text = SttEvent::Final {
                    text: format!("{seconds:.1} seconds of audio"),
                    start_ms: 0,
                    end_ms: (seconds * 1000.0) as u64,
                };
                Ok(Event::new(TurnId(0), 0, text))
            })
            .into_stream()
            .take_while(move |_| ready(!cancel.is_cancelled()))
            .boxed()
    }
}

/// How much longer than the scripted silence the tone is: 50 ms for each byte of text.
const STRETCH: usize = 50;
const TONE_HZ: f32 = 440.0;
const TONE_LEVEL: f32 = 0.2;

/// Stands in for text-to-speech: a tone as long as the text would take to say.
struct ToneTts;

impl Tts for ToneTts {
    fn capabilities(&self) -> Capabilities {
        ScriptedTts.capabilities()
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        ScriptedTts
            .run(input, cancel)
            .map(|event| {
                event.map(|mut event| {
                    if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                        *frame = tone(frame);
                    }
                    event
                })
            })
            .boxed()
    }
}

fn tone(silence: &AudioFrame) -> AudioFrame {
    let step = std::f32::consts::TAU * TONE_HZ / silence.sample_rate as f32;
    let samples = (0..silence.samples.len() * STRETCH)
        .map(|i| TONE_LEVEL * (i as f32 * step).sin())
        .collect();
    AudioFrame::new(samples, silence.sample_rate)
}
