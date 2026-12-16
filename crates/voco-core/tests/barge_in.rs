use voco_core::{
    AudioFrame, CancelTarget, Conversation, ConversationStep, Error, Event, HistoryEntry, MidInput,
    PlayedUpTo, TextRange, TtsOutput, TurnAction, TurnId, TurnSignal, TurnState,
};

fn audio(turn: u64, seq: u64, frames: usize, range: TextRange) -> Event<TtsOutput> {
    Event::new(
        TurnId(turn),
        seq,
        TtsOutput::Audio {
            frame: AudioFrame::new(vec![0.0; frames], 16_000),
            covers_text_range: range,
        },
    )
}

fn speaking_or_error(user: &str, agent: &str) -> Result<Conversation, Error> {
    let mut conversation = Conversation::new();
    conversation.handle(TurnSignal::SpeechStarted)?;
    conversation.user_text(user)?;
    conversation.handle(TurnSignal::EndOfTurn)?;
    conversation.agent_text(agent)?;
    Ok(conversation)
}

fn hello_world_or_error() -> Result<Conversation, Error> {
    let mut conversation = speaking_or_error("hi", "hello world")?;
    assert!(conversation.agent_audio(&audio(0, 0, 100, 0..6))?);
    assert!(conversation.agent_audio(&audio(0, 1, 100, 6..11))?);
    Ok(conversation)
}

#[test]
fn a_new_conversation_listens_with_empty_history() {
    let conversation = Conversation::new();
    assert_eq!(conversation.state(), TurnState::Listening);
    assert_eq!(conversation.current_turn(), None);
    assert!(conversation.history().is_empty());
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn handle_passes_the_turn_managers_actions_through() {
    let mut conversation = Conversation::new();
    let step = conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(step.actions, [TurnAction::StartTurn(TurnId(0))]);
    assert_eq!(step.mid_input, []);
    assert_eq!(conversation.state(), TurnState::UserSpeaking);
}

#[test]
fn an_illegal_signal_is_refused_and_changes_nothing() {
    let mut conversation = Conversation::new();
    assert!(matches!(
        conversation.handle(TurnSignal::InterruptionConfirmed),
        Err(Error::InvalidTransition(_))
    ));
    assert_eq!(conversation.state(), TurnState::Listening);
    assert!(conversation.history().is_empty());
}

#[test]
fn a_finished_turn_keeps_the_whole_agent_text() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(50));
    let step = conversation.handle(TurnSignal::AgentFinished).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(
        conversation.history().entries(),
        [HistoryEntry::user("hi"), HistoryEntry::agent("hello world")]
    );
    assert_eq!(conversation.state(), TurnState::Listening);
}

#[test]
fn speech_over_the_agent_pauses_and_records_nothing_yet() {
    let mut conversation = hello_world_or_error().unwrap();
    let step = conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(step.actions, [TurnAction::PausePlayback]);
    assert_eq!(conversation.state(), TurnState::AgentPaused);
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn an_interruption_keeps_only_the_played_text() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(150));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.actions,
        [
            TurnAction::Cancel(CancelTarget::Turn(TurnId(0))),
            TurnAction::FlushPlayback,
            TurnAction::StartTurn(TurnId(1)),
        ]
    );
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: "hello ".into()
        }]
    );
    assert_eq!(
        conversation.history().entries(),
        [
            HistoryEntry::user("hi"),
            HistoryEntry::interrupted_agent("hello ")
        ]
    );
    assert_eq!(conversation.state(), TurnState::UserSpeaking);
    assert_eq!(conversation.current_turn(), Some(TurnId(1)));
}

#[test]
fn an_interruption_without_pause_also_truncates() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(200));
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: "hello world".into()
        }]
    );
    assert_eq!(
        conversation.history().entries()[1],
        HistoryEntry::interrupted_agent("hello world")
    );
}

#[test]
fn an_interruption_before_any_audio_played_adds_no_agent_entry() {
    let mut conversation = hello_world_or_error().unwrap();
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: String::new()
        }]
    );
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn the_latest_played_position_is_used() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(99));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.handle(TurnSignal::BackchannelOrNoise).unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(100));
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: "hello ".into()
        }]
    );
}

#[test]
fn a_lower_played_position_does_not_move_back() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(100));
    conversation.played_up_to(TurnId(0), PlayedUpTo(99));
    assert_eq!(conversation.heard_text(), "hello ");
}

#[test]
fn late_audio_of_the_cancelled_turn_is_not_played() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert!(!conversation.agent_audio(&audio(0, 2, 100, 11..11)).unwrap());
    conversation.user_text("stop").unwrap();
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    conversation.agent_text("ok").unwrap();
    assert!(!conversation.agent_audio(&audio(0, 3, 100, 0..2)).unwrap());
    conversation.played_up_to(TurnId(1), PlayedUpTo(1_000));
    assert_eq!(conversation.heard_text(), "");
    assert!(conversation.agent_audio(&audio(1, 0, 10, 0..2)).unwrap());
    assert_eq!(conversation.heard_text(), "ok");
}

#[test]
fn audio_of_another_turn_is_not_played() {
    let mut conversation = speaking_or_error("hi", "hello").unwrap();
    assert!(!conversation.agent_audio(&audio(5, 0, 10, 0..5)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(10));
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn duplicate_and_reordered_audio_is_not_played() {
    let mut conversation = speaking_or_error("hi", "hello").unwrap();
    assert!(conversation.agent_audio(&audio(0, 1, 10, 0..2)).unwrap());
    assert!(!conversation.agent_audio(&audio(0, 1, 10, 2..4)).unwrap());
    assert!(!conversation.agent_audio(&audio(0, 0, 10, 2..4)).unwrap());
    assert!(conversation.agent_audio(&audio(0, 2, 10, 2..5)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(20));
    assert_eq!(conversation.heard_text(), "hello");
}

#[test]
fn tts_done_is_admitted_but_not_played() {
    let mut conversation = speaking_or_error("hi", "hello").unwrap();
    let done = Event::new(TurnId(0), 0, TtsOutput::Done);
    assert!(!conversation.agent_audio(&done).unwrap());
}

#[test]
fn agent_audio_while_paused_is_still_recorded() {
    let mut conversation = speaking_or_error("hi", "hello world").unwrap();
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert!(conversation.agent_audio(&audio(0, 0, 10, 0..5)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(10));
    assert_eq!(conversation.heard_text(), "hello");
}

#[test]
fn a_bad_text_range_from_tts_is_an_error() {
    let mut conversation = speaking_or_error("hi", "hello").unwrap();
    assert!(matches!(
        conversation.agent_audio(&audio(0, 0, 10, 0..6)),
        Err(Error::Backend(_))
    ));
}

#[test]
fn user_text_is_only_taken_while_the_user_has_the_turn() {
    let mut conversation = Conversation::new();
    assert!(matches!(
        conversation.user_text("hi"),
        Err(Error::InvalidTransition(_))
    ));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.handle(TurnSignal::StablePartial).unwrap();
    assert!(conversation.user_text("hi").is_ok());
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    assert!(matches!(
        conversation.user_text("more"),
        Err(Error::InvalidTransition(_))
    ));
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn agent_text_is_only_taken_while_the_agent_has_the_turn() {
    let mut conversation = Conversation::new();
    assert!(matches!(
        conversation.agent_text("x"),
        Err(Error::InvalidTransition(_))
    ));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert!(matches!(
        conversation.agent_text("x"),
        Err(Error::InvalidTransition(_))
    ));
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    assert!(conversation.agent_text("x").is_ok());
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert!(conversation.agent_text("y").is_ok());
}

#[test]
fn agent_audio_outside_the_agents_turn_is_not_played() {
    let mut conversation = Conversation::new();
    assert!(!conversation.agent_audio(&audio(0, 0, 10, 0..0)).unwrap());
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert!(!conversation.agent_audio(&audio(0, 0, 10, 0..0)).unwrap());
}

#[test]
fn a_finished_turn_with_no_agent_text_adds_no_agent_entry() {
    let mut conversation = speaking_or_error("hi", "").unwrap();
    conversation.handle(TurnSignal::AgentFinished).unwrap();
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn the_next_turn_starts_with_a_fresh_tracker() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(200));
    conversation.handle(TurnSignal::AgentFinished).unwrap();
    assert_eq!(conversation.heard_text(), "");
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.user_text("again").unwrap();
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    conversation.agent_text("yes").unwrap();
    assert!(conversation.agent_audio(&audio(1, 0, 10, 0..3)).unwrap());
    conversation.played_up_to(TurnId(1), PlayedUpTo(9));
    assert_eq!(conversation.heard_text(), "");
    conversation.played_up_to(TurnId(1), PlayedUpTo(10));
    assert_eq!(conversation.heard_text(), "yes");
}

#[test]
fn a_position_reported_while_the_user_speaks_is_ignored() {
    let mut conversation = Conversation::new();
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    conversation.user_text("hi").unwrap();
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    conversation.agent_text("hello world").unwrap();
    assert!(conversation.agent_audio(&audio(0, 0, 100, 0..11)).unwrap());
    assert_eq!(conversation.heard_text(), "");
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: String::new()
        }]
    );
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn a_position_reported_after_the_agent_finished_is_ignored() {
    let mut conversation = hello_world_or_error().unwrap();
    conversation.handle(TurnSignal::AgentFinished).unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.user_text("again").unwrap();
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    conversation.agent_text("yes").unwrap();
    assert!(conversation.agent_audio(&audio(1, 0, 10, 0..3)).unwrap());
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn a_leading_chunk_of_zero_frames_is_not_heard_at_sample_zero() {
    let mut conversation = speaking_or_error("hi", "hello world").unwrap();
    assert!(conversation.agent_audio(&audio(0, 0, 0, 0..5)).unwrap());
    assert!(conversation.agent_audio(&audio(0, 1, 100, 5..11)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(0));
    let step = conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: String::new()
        }]
    );
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn a_refused_chunk_can_be_sent_again_with_the_same_seq() {
    let mut conversation = speaking_or_error("hi", "hello").unwrap();
    assert!(matches!(
        conversation.agent_audio(&audio(0, 0, 10, 0..6)),
        Err(Error::Backend(_))
    ));
    assert!(conversation.agent_audio(&audio(0, 0, 10, 0..5)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(10));
    assert_eq!(conversation.heard_text(), "hello");
}
