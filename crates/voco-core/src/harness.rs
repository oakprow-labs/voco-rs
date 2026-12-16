use futures::StreamExt;
use futures::stream;

use crate::types::{
    AudioFrame, CancelToken, Error, Event, Mid, MidInput, MidOutput, Stt, SttEvent, TextKind, Tts,
    TtsInput, TtsOutput, TurnId,
};

/// A stage of the pipeline that ran during a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// Speech to text.
    Stt,
    /// The mid stage, which decides what the agent says.
    Mid,
    /// Text to speech.
    Tts,
}

/// What a conversation produced, returned by [`run_conversation`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ConversationReport {
    /// The stages that ran, in order.
    pub stages: Vec<Stage>,
    /// The final transcripts of what the user said.
    pub user_text: Vec<String>,
    /// The text the agent answered with.
    pub agent_text: String,
    /// The audio the conversation produced: the spoken answer, or the mid stage's audio output.
    pub audio: Vec<AudioFrame>,
}

fn numbered<T>(turn_id: TurnId, items: Vec<T>) -> Vec<Event<T>> {
    items
        .into_iter()
        .zip(0..)
        .map(|(kind, seq)| Event::new(turn_id, seq, kind))
        .collect()
}

async fn collect<T: Send + 'static>(
    events: crate::types::EventStream<T>,
) -> Result<Vec<Event<T>>, Error> {
    events.collect::<Vec<_>>().await.into_iter().collect()
}

/// Runs `input` through one whole conversation turn and reports the result.
///
/// A text mid runs speech to text, then the mid stage, then text to speech. An audio mid receives the input audio directly and the other stages are skipped.
///
/// # Errors
///
/// Returns [`Error::Unsupported`] unless `mid` is text in and text out, or audio in and audio out, [`Error::Backend`] if the mid stage reports an error, and any error a stage returns.
pub async fn run_conversation(
    stt: &dyn Stt,
    mid: &dyn Mid,
    tts: &dyn Tts,
    input: Vec<AudioFrame>,
) -> Result<ConversationReport, Error> {
    let caps = mid.capabilities();
    match (
        caps.takes_text,
        caps.takes_audio,
        caps.emits_text,
        caps.emits_audio,
    ) {
        (true, false, true, false) => text_conversation(stt, mid, tts, input).await,
        (false, true, false, true) => audio_conversation(mid, input).await,
        _ => Err(Error::Unsupported(
            "mid must be text in and text out, or audio in and audio out".into(),
        )),
    }
}

async fn text_conversation(
    stt: &dyn Stt,
    mid: &dyn Mid,
    tts: &dyn Tts,
    input: Vec<AudioFrame>,
) -> Result<ConversationReport, Error> {
    let heard = collect(stt.run(stream::iter(input).boxed(), CancelToken::new())).await?;
    let turn_id = heard.first().map_or(TurnId(0), |event| event.turn_id);
    let user_text: Vec<String> = heard
        .into_iter()
        .filter_map(|event| match event.kind {
            SttEvent::Final { text, .. } => Some(text),
            _ => None,
        })
        .collect();

    let user_input = user_text.iter().map(|text| MidInput::UserText {
        kind: TextKind::Final,
        text: text.clone(),
        speculative: false,
    });
    let mid_input = stream::iter(numbered(turn_id, user_input.collect())).boxed();
    let mut agent_text = String::new();
    for event in collect(mid.run(mid_input, CancelToken::new())).await? {
        match event.kind {
            MidOutput::TextDelta { text } => agent_text.push_str(&text),
            MidOutput::Error { message } => return Err(Error::Backend(message)),
            _ => {}
        }
    }

    let mut tts_input = Vec::new();
    if !agent_text.is_empty() {
        tts_input.push(TtsInput::Text {
            delta: agent_text.clone(),
        });
    }
    tts_input.push(TtsInput::Flush);
    let tts_input = stream::iter(numbered(turn_id, tts_input)).boxed();
    let audio = collect(tts.run(tts_input, CancelToken::new()))
        .await?
        .into_iter()
        .filter_map(|event| match event.kind {
            TtsOutput::Audio { frame, .. } => Some(frame),
            _ => None,
        })
        .collect();

    Ok(ConversationReport {
        stages: vec![Stage::Stt, Stage::Mid, Stage::Tts],
        user_text,
        agent_text,
        audio,
    })
}

async fn audio_conversation(
    mid: &dyn Mid,
    input: Vec<AudioFrame>,
) -> Result<ConversationReport, Error> {
    let frames = input.into_iter().map(|frame| MidInput::UserAudio { frame });
    let mid_input = stream::iter(numbered(TurnId(0), frames.collect())).boxed();
    let mut audio = Vec::new();
    for event in collect(mid.run(mid_input, CancelToken::new())).await? {
        match event.kind {
            MidOutput::AudioFrame { frame } => audio.push(frame),
            MidOutput::Error { message } => return Err(Error::Backend(message)),
            _ => {}
        }
    }
    Ok(ConversationReport {
        stages: vec![Stage::Mid],
        audio,
        ..ConversationReport::default()
    })
}
