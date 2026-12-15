use voco_core::{Event, MidOutput, TtsOutput, TurnId};

use crate::AguiEvent;

#[derive(Debug)]
pub struct AguiMapper {
    thread_id: String,
}

impl AguiMapper {
    pub fn new(thread_id: impl Into<String>) -> Self {
        Self {
            thread_id: thread_id.into(),
        }
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    pub fn start_turn(&mut self, _turn: TurnId) -> Vec<AguiEvent> {
        Vec::new()
    }

    pub fn mid(&mut self, _event: &Event<MidOutput>) -> Vec<AguiEvent> {
        Vec::new()
    }

    pub fn tts(&mut self, _event: &Event<TtsOutput>) -> Vec<AguiEvent> {
        Vec::new()
    }

    pub fn finish_turn(&mut self, _turn: TurnId) -> Vec<AguiEvent> {
        Vec::new()
    }

    pub fn cancel_turn(&mut self, _turn: TurnId) -> Vec<AguiEvent> {
        Vec::new()
    }
}
