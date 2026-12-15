use crate::types::{AudioFrame, Error, Mid, Stt, Tts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    Stt,
    Mid,
    Tts,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ConversationReport {
    pub stages: Vec<Stage>,
    pub user_text: Vec<String>,
    pub agent_text: String,
    pub audio: Vec<AudioFrame>,
}

pub async fn run_conversation(
    _stt: &dyn Stt,
    _mid: &dyn Mid,
    _tts: &dyn Tts,
    _input: Vec<AudioFrame>,
) -> Result<ConversationReport, Error> {
    Ok(ConversationReport::default())
}
