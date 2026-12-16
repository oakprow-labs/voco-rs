use futures::StreamExt;
use futures::stream;

use voco_core::{
    AudioFrame, CancelToken, Error, Event, EventStream, Mid, MidInput, MidOutput, Stt, SttEvent,
    TextKind, Tts, TtsInput, TtsOutput, TurnId,
};

use crate::encode::{Encoder, WireError, WireKind};

/// The lines and audio of a whole conversation, as [`conversation_log`] returns them.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WireLog {
    /// The encoded lines in order, without newlines.
    pub lines: Vec<String>,
    /// The audio frames in order; the frame with id `n` in a line is `audio[n]`.
    pub audio: Vec<AudioFrame>,
}

impl WireLog {
    /// The lines joined with a newline after each, ready to write as a JSON Lines file.
    pub fn to_jsonl(&self) -> String {
        self.lines.iter().map(|line| format!("{line}\n")).collect()
    }

    fn append<T: WireKind>(&mut self, enc: &mut Encoder, event: &Event<T>) -> Result<(), Error> {
        let encoded = enc
            .encode(event)
            .map_err(|e: WireError| Error::Unsupported(e.to_string()))?;
        self.lines.push(encoded.json);
        self.audio.extend(encoded.audio);
        Ok(())
    }
}

fn numbered<T>(turn_id: TurnId, items: Vec<T>) -> Vec<Event<T>> {
    items
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(turn_id, seq, kind))
        .collect()
}

async fn collect<T: Send + 'static>(events: EventStream<T>) -> Result<Vec<Event<T>>, Error> {
    events.collect::<Vec<_>>().await.into_iter().collect()
}

/// Runs `input` through the stages and returns the wire log of every event they produce.
///
/// A text mid (text in, text out) is run behind `stt` and in front of `tts`. An audio mid (audio in, audio out) is run on its own, and `stt` and `tts` are not used. Any other mid fails with [`Error::Unsupported`]. A mid that reports [`MidOutput::Error`] fails the call with [`Error::Backend`].
pub async fn conversation_log(
    stt: &dyn Stt,
    mid: &dyn Mid,
    tts: &dyn Tts,
    input: Vec<AudioFrame>,
    cancel: CancelToken,
) -> Result<WireLog, Error> {
    let caps = mid.capabilities();
    match (
        caps.takes_text,
        caps.takes_audio,
        caps.emits_text,
        caps.emits_audio,
    ) {
        (true, false, true, false) => text_log(stt, mid, tts, input, cancel).await,
        (false, true, false, true) => audio_log(mid, input, cancel).await,
        _ => Err(Error::Unsupported(
            "mid must be text in and text out, or audio in and audio out".into(),
        )),
    }
}

async fn text_log(
    stt: &dyn Stt,
    mid: &dyn Mid,
    tts: &dyn Tts,
    input: Vec<AudioFrame>,
    cancel: CancelToken,
) -> Result<WireLog, Error> {
    let mut log = WireLog::default();
    let mut enc = Encoder::new();

    let heard = collect(stt.run(stream::iter(input).boxed(), cancel.clone())).await?;
    let turn_id = heard.first().map_or(TurnId(0), |event| event.turn_id);
    for event in &heard {
        log.append(&mut enc, event)?;
    }
    let user_text: Vec<String> = heard
        .into_iter()
        .filter_map(|event| match event.kind {
            SttEvent::Final { text, .. } => Some(text),
            _ => None,
        })
        .collect();

    let user_input = user_text.into_iter().map(|text| MidInput::UserText {
        kind: TextKind::Final,
        text,
        speculative: false,
    });
    let mid_input = stream::iter(numbered(turn_id, user_input.collect())).boxed();
    let mut agent_text = String::new();
    for event in collect(mid.run(mid_input, cancel.clone())).await? {
        log.append(&mut enc, &event)?;
        match event.kind {
            MidOutput::TextDelta { text } => agent_text.push_str(&text),
            MidOutput::Error { message } => return Err(Error::Backend(message)),
            _ => {}
        }
    }

    let mut tts_input = Vec::new();
    if !agent_text.is_empty() {
        tts_input.push(TtsInput::Text { delta: agent_text });
    }
    tts_input.push(TtsInput::Flush);
    let tts_input = stream::iter(numbered(turn_id, tts_input)).boxed();
    for event in collect::<TtsOutput>(tts.run(tts_input, cancel)).await? {
        log.append(&mut enc, &event)?;
    }
    Ok(log)
}

async fn audio_log(
    mid: &dyn Mid,
    input: Vec<AudioFrame>,
    cancel: CancelToken,
) -> Result<WireLog, Error> {
    let mut log = WireLog::default();
    let mut enc = Encoder::new();
    let frames = input.into_iter().map(|frame| MidInput::UserAudio { frame });
    let mid_input = stream::iter(numbered(TurnId(0), frames.collect())).boxed();
    for event in collect(mid.run(mid_input, cancel)).await? {
        log.append(&mut enc, &event)?;
        if let MidOutput::Error { message } = event.kind {
            return Err(Error::Backend(message));
        }
    }
    Ok(log)
}
