use voco_core::{
    AudioFrame, CancelTarget, Conversation, ConversationStep, Error, Event, HistoryEntry, MidInput,
    OverlapClass, OverlapConfig, OverlapCounts, OverlapInput, PlayedUpTo, TextRange, TtsOutput,
    TurnAction, TurnId, TurnSignal, TurnState,
};

fn audio(seq: u64, frames: usize, range: TextRange) -> Event<TtsOutput> {
    Event::new(
        TurnId(0),
        seq,
        TtsOutput::Audio {
            frame: AudioFrame::new(vec![0.0; frames], 16_000),
            covers_text_range: range,
        },
    )
}

fn paused_with(config: OverlapConfig) -> Result<Conversation, Error> {
    let mut conversation = Conversation::with_overlap_config(config);
    conversation.handle(TurnSignal::SpeechStarted)?;
    conversation.user_text("hi")?;
    conversation.handle(TurnSignal::EndOfTurn)?;
    conversation.agent_text("hello world")?;
    assert!(conversation.agent_audio(&audio(0, 100, 0..6))?);
    assert!(conversation.agent_audio(&audio(1, 100, 6..11))?);
    conversation.played_up_to(PlayedUpTo(150));
    let step = conversation.handle(TurnSignal::SpeechStarted)?;
    assert_eq!(step.actions, [TurnAction::PausePlayback]);
    Ok(conversation)
}

fn paused() -> Conversation {
    let conversation = paused_with(OverlapConfig::default());
    assert!(conversation.is_ok(), "{conversation:?}");
    conversation.unwrap_or_default()
}

fn transcript(text: &str) -> OverlapInput {
    OverlapInput::Transcript { text: text.into() }
}

fn counts(noise: u64, backchannel: u64, interruption: u64) -> OverlapCounts {
    let mut counts = OverlapCounts::default();
    counts.noise = noise;
    counts.backchannel = backchannel;
    counts.interruption = interruption;
    counts
}

fn assert_resumed(step: &ConversationStep, class: OverlapClass) {
    assert_eq!(step.actions, [TurnAction::ResumePlayback]);
    assert_eq!(step.mid_input, []);
    assert_eq!(step.overlap, Some(class));
}

fn assert_interrupted(conversation: &Conversation, step: &ConversationStep) {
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
    assert_eq!(step.overlap, Some(OverlapClass::Interruption));
    assert_eq!(conversation.state(), TurnState::UserSpeaking);
    assert_eq!(
        conversation.history().entries(),
        [
            HistoryEntry::user("hi"),
            HistoryEntry::interrupted_agent("hello ")
        ]
    );
}

#[test]
fn a_new_conversation_uses_the_default_overlap_config_and_counts_nothing() {
    let conversation = Conversation::new();
    assert_eq!(conversation.overlap_counts(), OverlapCounts::default());
    assert_eq!(conversation.overlap_config().min_words(), 3);
}

#[test]
fn a_short_sound_without_words_resumes_as_noise() {
    let mut conversation = paused();
    let step = conversation
        .overlap(100, OverlapInput::SpeechStopped)
        .unwrap();
    assert_resumed(&step, OverlapClass::Noise);
    assert_eq!(conversation.state(), TurnState::AgentSpeaking);
    assert_eq!(conversation.overlap_counts(), counts(1, 0, 0));
    assert_eq!(conversation.history().entries(), [HistoryEntry::user("hi")]);
}

#[test]
fn a_backchannel_resumes_and_is_counted() {
    let mut conversation = paused();
    let step = conversation.overlap(200, transcript("mm-hm")).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::AgentPaused);
    let step = conversation
        .overlap(350, OverlapInput::SpeechStopped)
        .unwrap();
    assert_resumed(&step, OverlapClass::Backchannel);
    assert_eq!(conversation.overlap_counts(), counts(0, 1, 0));
}

#[test]
fn three_words_interrupt_and_keep_the_heard_text() {
    let mut conversation = paused();
    let step = conversation
        .overlap(400, transcript("no wait stop"))
        .unwrap();
    assert_interrupted(&conversation, &step);
    assert_eq!(conversation.overlap_counts(), counts(0, 0, 1));
}

#[test]
fn a_word_interrupts_once_the_speech_lasts_the_minimum() {
    let mut conversation = paused();
    let step = conversation.overlap(100, transcript("stop")).unwrap();
    assert_eq!(step, ConversationStep::default());
    let step = conversation.overlap(499, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    let step = conversation.overlap(500, OverlapInput::Tick).unwrap();
    assert_interrupted(&conversation, &step);
}

#[test]
fn speech_stopping_at_the_confirmation_instant_waits_for_words() {
    let mut conversation = paused();
    let step = conversation
        .overlap(500, OverlapInput::SpeechStopped)
        .unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::AgentPaused);
}

#[test]
fn speech_stopping_just_before_the_confirmation_instant_resumes() {
    let mut conversation = paused();
    let step = conversation
        .overlap(499, OverlapInput::SpeechStopped)
        .unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn a_confirmed_sound_without_words_resumes_at_the_timeout() {
    let mut conversation = paused();
    conversation
        .overlap(800, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation.overlap(2_499, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::AgentPaused);
    let step = conversation.overlap(2_500, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
    assert_eq!(conversation.overlap_counts(), counts(1, 0, 0));
}

#[test]
fn words_just_before_the_timeout_interrupt() {
    let mut conversation = paused();
    conversation
        .overlap(800, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation.overlap(2_499, transcript("hold on")).unwrap();
    assert_interrupted(&conversation, &step);
}

#[test]
fn words_at_the_timeout_instant_win_when_they_arrive_first() {
    let mut conversation = paused();
    conversation
        .overlap(800, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation.overlap(2_500, transcript("hold on")).unwrap();
    assert_interrupted(&conversation, &step);
}

#[test]
fn the_timeout_counts_from_confirmation_across_a_restart() {
    let mut conversation = paused();
    conversation
        .overlap(600, OverlapInput::SpeechStopped)
        .unwrap();
    conversation
        .overlap(1_000, OverlapInput::SpeechStarted)
        .unwrap();
    let step = conversation.overlap(2_499, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    let step = conversation.overlap(2_500, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn confirmation_in_a_later_segment_starts_the_timeout_there() {
    let mut conversation = paused();
    conversation
        .overlap(300, OverlapInput::SpeechStopped)
        .unwrap();
    conversation
        .overlap(1_000, OverlapInput::SpeechStarted)
        .unwrap();
    let step = conversation.overlap(3_199, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    let step = conversation.overlap(3_200, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn a_wordless_sound_that_never_stops_waits_just_under_the_timeout() {
    let mut conversation = paused();
    let step = conversation.overlap(2_499, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::AgentPaused);
}

#[test]
fn a_wordless_sound_that_never_stops_resumes_at_the_timeout() {
    let mut conversation = paused();
    let step = conversation.overlap(2_500, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
    assert_eq!(conversation.overlap_counts(), counts(1, 0, 0));
}

#[test]
fn a_wordless_sound_that_never_stops_resumes_just_after_the_timeout() {
    let mut conversation = paused();
    let step = conversation.overlap(2_501, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn times_at_the_end_of_the_clock_do_not_overflow() {
    let mut conversation = paused();
    conversation
        .overlap(600, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation
        .overlap(u64::MAX, OverlapInput::SpeechStarted)
        .unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn a_time_going_back_is_taken_as_the_latest_time() {
    let mut conversation = paused();
    conversation
        .overlap(800, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation.overlap(10, OverlapInput::Tick).unwrap();
    assert_eq!(step, ConversationStep::default());
    let step = conversation.overlap(2_800, OverlapInput::Tick).unwrap();
    assert_resumed(&step, OverlapClass::Noise);
}

#[test]
fn a_later_transcript_replaces_the_earlier_one() {
    let mut conversation = paused();
    conversation.overlap(100, transcript("st")).unwrap();
    conversation.overlap(200, transcript("mm-hm")).unwrap();
    let step = conversation
        .overlap(300, OverlapInput::SpeechStopped)
        .unwrap();
    assert_resumed(&step, OverlapClass::Backchannel);
}

#[test]
fn overlap_input_outside_a_pause_is_ignored() {
    let mut conversation = Conversation::new();
    let step = conversation.overlap(100, transcript("a b c")).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::Listening);

    let mut conversation = paused();
    conversation
        .overlap(100, OverlapInput::SpeechStopped)
        .unwrap();
    let step = conversation.overlap(150, transcript("a b c")).unwrap();
    assert_eq!(step, ConversationStep::default());
    assert_eq!(conversation.state(), TurnState::AgentSpeaking);
    assert_eq!(conversation.overlap_counts(), counts(1, 0, 0));
}

#[test]
fn a_new_pause_starts_a_fresh_overlap() {
    let mut conversation = paused();
    conversation.overlap(100, transcript("mm-hm")).unwrap();
    conversation
        .overlap(200, OverlapInput::SpeechStopped)
        .unwrap();
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    let step = conversation
        .overlap(50, OverlapInput::SpeechStopped)
        .unwrap();
    assert_resumed(&step, OverlapClass::Noise);
    assert_eq!(conversation.overlap_counts(), counts(1, 1, 0));
}

#[test]
fn the_heard_text_moves_on_after_a_resume() {
    let mut conversation = paused();
    conversation
        .overlap(100, OverlapInput::SpeechStopped)
        .unwrap();
    conversation.played_up_to(PlayedUpTo(200));
    conversation.handle(TurnSignal::SpeechStarted).unwrap();
    let step = conversation
        .overlap(300, transcript("that is wrong"))
        .unwrap();
    assert_eq!(
        step.mid_input,
        [MidInput::Interrupted {
            heard_text: "hello world".into()
        }]
    );
}

#[test]
fn a_resumed_turn_finishes_with_the_whole_agent_text() {
    let mut conversation = paused();
    conversation
        .overlap(100, OverlapInput::SpeechStopped)
        .unwrap();
    conversation.handle(TurnSignal::AgentFinished).unwrap();
    assert_eq!(
        conversation.history().entries(),
        [HistoryEntry::user("hi"), HistoryEntry::agent("hello world")]
    );
}

#[test]
fn signals_sent_by_hand_are_not_counted() {
    let mut conversation = paused();
    conversation.handle(TurnSignal::BackchannelOrNoise).unwrap();
    assert_eq!(conversation.overlap_counts(), OverlapCounts::default());
}

#[test]
fn a_custom_config_changes_the_thresholds() {
    let mut conversation = paused_with(OverlapConfig::default().with_min_words(1)).unwrap();
    let step = conversation.overlap(10, transcript("mm-hm")).unwrap();
    assert_interrupted(&conversation, &step);
}
