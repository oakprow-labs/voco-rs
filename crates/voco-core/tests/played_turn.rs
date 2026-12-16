use voco_core::{
    AudioFrame, Conversation, Error, Event, HistoryEntry, MidInput, OverlapInput, PlayedUpTo,
    TextRange, TtsOutput, TurnId, TurnSignal, TurnState,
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

fn first_turn() -> Result<Conversation, Error> {
    let mut conversation = Conversation::new();
    conversation.handle(TurnSignal::SpeechStarted)?;
    conversation.user_text("hi")?;
    conversation.handle(TurnSignal::EndOfTurn)?;
    conversation.agent_text("hello world")?;
    assert!(conversation.agent_audio(&audio(0, 0, 100, 0..6))?);
    assert!(conversation.agent_audio(&audio(0, 1, 100, 6..11))?);
    Ok(conversation)
}

fn second_turn_after_interruption() -> Result<Conversation, Error> {
    let mut conversation = first_turn()?;
    conversation.played_up_to(TurnId(0), PlayedUpTo(150));
    conversation.handle(TurnSignal::SpeechStarted)?;
    conversation.handle(TurnSignal::InterruptionConfirmed)?;
    assert_eq!(conversation.current_turn(), Some(TurnId(1)));
    conversation.user_text("again")?;
    conversation.handle(TurnSignal::EndOfTurn)?;
    conversation.agent_text("yes sir")?;
    assert!(conversation.agent_audio(&audio(1, 0, 100, 0..3))?);
    assert!(conversation.agent_audio(&audio(1, 1, 100, 3..7))?);
    Ok(conversation)
}

#[test]
fn a_report_for_the_current_turn_is_kept_and_the_largest_wins() {
    let mut conversation = first_turn().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(150));
    conversation.played_up_to(TurnId(0), PlayedUpTo(120));
    conversation
        .handle(TurnSignal::InterruptionConfirmed)
        .unwrap();
    assert_eq!(
        conversation.history().entries(),
        [
            HistoryEntry::user("hi"),
            HistoryEntry::interrupted_agent("hello ")
        ]
    );
}

#[test]
fn a_report_from_the_flushed_turn_is_ignored_in_the_next_agent_turn() {
    let mut conversation = second_turn_after_interruption().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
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
    assert_eq!(
        conversation.history().entries().last(),
        Some(&HistoryEntry::user("again"))
    );
}

#[test]
fn a_report_for_the_new_turn_counts_after_a_stale_one_was_dropped() {
    let mut conversation = second_turn_after_interruption().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    conversation.played_up_to(TurnId(1), PlayedUpTo(100));
    assert_eq!(conversation.heard_text(), "yes");
}

#[test]
fn a_report_from_the_finished_turn_is_ignored_in_the_next_agent_turn() {
    let mut conversation = first_turn().unwrap();
    conversation.handle(TurnSignal::AgentFinished).unwrap();
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.user_text("again").unwrap();
    conversation.handle(TurnSignal::EndOfTurn).unwrap();
    conversation.agent_text("yes").unwrap();
    assert!(conversation.agent_audio(&audio(1, 0, 10, 0..3)).unwrap());
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn a_report_for_a_future_turn_is_ignored() {
    let mut conversation = first_turn().unwrap();
    conversation.played_up_to(TurnId(1), PlayedUpTo(1_000));
    conversation.played_up_to(TurnId(u64::MAX), PlayedUpTo(1_000));
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn a_report_outside_the_agents_turn_is_ignored_for_every_id() {
    let mut conversation = Conversation::new();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    assert_eq!(conversation.state(), TurnState::UserSpeaking);
    conversation.handle(TurnSignal::StablePartial).unwrap();
    assert_eq!(conversation.state(), TurnState::Speculating);
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    assert_eq!(conversation.heard_text(), "");
}

#[test]
fn a_resume_after_an_overlap_pause_keeps_the_turn_id_valid() {
    let mut conversation = first_turn().unwrap();
    conversation.played_up_to(TurnId(0), PlayedUpTo(150));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(conversation.state(), TurnState::AgentPaused);
    conversation
        .overlap(100, OverlapInput::SpeechStopped)
        .unwrap();
    assert_eq!(conversation.state(), TurnState::AgentSpeaking);
    assert_eq!(conversation.current_turn(), Some(TurnId(0)));
    conversation.played_up_to(TurnId(0), PlayedUpTo(200));
    assert_eq!(conversation.heard_text(), "hello world");
}

#[test]
fn a_stale_report_during_the_new_turns_pause_is_ignored() {
    let mut conversation = second_turn_after_interruption().unwrap();
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(conversation.state(), TurnState::AgentPaused);
    conversation.played_up_to(TurnId(0), PlayedUpTo(1_000));
    assert_eq!(conversation.heard_text(), "");
}
