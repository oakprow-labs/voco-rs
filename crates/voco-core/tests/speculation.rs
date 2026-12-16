use std::time::Duration;

use voco_core::{
    AudioFrame, Capabilities, Error, MidInput, MidOutput, SpecId, SpeculationAction,
    SpeculationConfig, SpeculationOutcome, SpeculationStats, Speculator, SttEvent, TextKind,
    ToolCall, TtsInput, Usage,
};

const QUESTION: &str = "what time is it";

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn config() -> SpeculationConfig {
    SpeculationConfig::default()
        .enabled(true)
        .min_stable_words(2)
        .min_silence(ms(200))
        .min_end_of_turn_p(0.5)
        .max_speech_duration(Duration::from_secs(10))
        .max_retries(3)
        .max_edit_distance(0.0)
}

fn speculating_mid() -> Capabilities {
    Capabilities::default()
        .takes_text(true)
        .emits_text(true)
        .can_speculate(true)
}

fn speculator(config: SpeculationConfig) -> Speculator {
    Speculator::new(config, &speculating_mid())
}

fn partial(text: &str, stable_prefix_len: usize) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len,
    }
}

fn stable(text: &str) -> SttEvent {
    partial(text, text.len())
}

fn start(text: &str) -> SpeculationAction {
    SpeculationAction::Start { text: text.into() }
}

fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta { text: text.into() }
}

fn done(output_tokens: u64) -> MidOutput {
    MidOutput::Done {
        usage: Usage::new(0, output_tokens),
    }
}

fn tts_text(text: &str) -> TtsInput {
    TtsInput::Text { delta: text.into() }
}

fn final_input(text: &str) -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: text.into(),
        speculative: false,
    }
}

fn heard(speculator: &mut Speculator, text: &str) -> Vec<SpeculationAction> {
    let mut actions = speculator.observe(ms(0), &SttEvent::SpeechStarted);
    actions.extend(speculator.observe(ms(100), &stable(text)));
    actions
}

fn speculating(speculator: &mut Speculator, text: &str, spec: SpecId) -> Result<(), Error> {
    assert!(heard(speculator, text).is_empty());
    assert_eq!(
        speculator.observe(ms(500), &SttEvent::SpeechStopped),
        vec![]
    );
    assert_eq!(speculator.tick(ms(700)), vec![start(text)]);
    let input = speculator.start(ms(700), spec)?;
    assert_eq!(
        input,
        MidInput::UserText {
            kind: TextKind::Partial,
            text: text.into(),
            speculative: true,
        }
    );
    Ok(())
}

#[test]
fn defaults_are_off_and_conservative() {
    let config = SpeculationConfig::default();
    assert!(!config.enabled);
    assert_eq!(config.min_stable_words, 2);
    assert_eq!(config.min_silence, ms(200));
    assert_eq!(config.min_end_of_turn_p, 0.5);
    assert_eq!(config.max_speech_duration, Duration::from_secs(10));
    assert_eq!(config.max_retries, 3);
    assert_eq!(config.max_edit_distance, 0.0);
    assert_eq!(SpeculationStats::default().hits, 0);
}

#[test]
fn the_global_switch_and_the_mid_capability_both_gate_speculation() {
    let mut off = speculator(config().enabled(false));
    assert!(!off.is_active());
    heard(&mut off, QUESTION);
    assert!(off.observe(ms(500), &SttEvent::SpeechStopped).is_empty());
    assert!(off.tick(ms(10_000)).is_empty());

    let plain = Capabilities::default().takes_text(true).emits_text(true);
    let mut unable = Speculator::new(config(), &plain);
    assert!(!unable.is_active());
    heard(&mut unable, QUESTION);
    assert!(unable.observe(ms(500), &SttEvent::SpeechStopped).is_empty());
    assert!(unable.tick(ms(10_000)).is_empty());

    assert!(speculator(config()).is_active());
}

#[test]
fn silence_starts_a_speculation_at_the_threshold_not_before() {
    let mut s = speculator(config());
    heard(&mut s, QUESTION);
    assert!(s.observe(ms(500), &SttEvent::SpeechStopped).is_empty());
    assert!(s.tick(ms(699)).is_empty());
    assert!(
        s.tick(ms(700) - Duration::from_nanos(1)).is_empty(),
        "just under the silence threshold"
    );
    assert_eq!(s.tick(ms(700)), vec![start(QUESTION)]);
}

#[test]
fn silence_over_the_threshold_starts_on_the_first_tick() {
    let mut s = speculator(config());
    heard(&mut s, QUESTION);
    s.observe(ms(500), &SttEvent::SpeechStopped);
    assert_eq!(s.tick(ms(701)), vec![start(QUESTION)]);
}

#[test]
fn a_zero_silence_threshold_starts_at_speech_stopped() {
    let mut s = speculator(config().min_silence(Duration::ZERO));
    heard(&mut s, QUESTION);
    assert_eq!(
        s.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start(QUESTION)]
    );
}

#[test]
fn an_end_of_turn_hint_starts_at_the_threshold_not_below() {
    let below = 0.5_f32.next_down();
    let mut s = speculator(config());
    heard(&mut s, QUESTION);
    assert!(
        s.observe(ms(200), &SttEvent::EndOfTurnHint { p: below })
            .is_empty()
    );
    assert_eq!(
        s.observe(ms(210), &SttEvent::EndOfTurnHint { p: 0.5 }),
        vec![start(QUESTION)]
    );

    let mut over = speculator(config());
    heard(&mut over, QUESTION);
    assert_eq!(
        over.observe(
            ms(200),
            &SttEvent::EndOfTurnHint {
                p: 0.5_f32.next_up()
            }
        ),
        vec![start(QUESTION)]
    );
}

#[test]
fn stable_words_must_reach_the_minimum() {
    let mut under = speculator(config().min_stable_words(3).min_silence(Duration::ZERO));
    heard(&mut under, "what time");
    assert!(under.observe(ms(500), &SttEvent::SpeechStopped).is_empty());

    let mut at = speculator(config().min_stable_words(3).min_silence(Duration::ZERO));
    heard(&mut at, "what time is");
    assert_eq!(
        at.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start("what time is")]
    );

    let mut over = speculator(config().min_stable_words(3).min_silence(Duration::ZERO));
    heard(&mut over, QUESTION);
    assert_eq!(
        over.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start(QUESTION)]
    );
}

#[test]
fn only_the_stable_prefix_is_speculated_and_a_cut_word_is_left_out() {
    let mut s = speculator(config().min_silence(Duration::ZERO));
    s.observe(ms(0), &SttEvent::SpeechStarted);
    s.observe(ms(100), &partial("what time is it", 11));
    assert_eq!(
        s.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start("what time")]
    );

    let mut word_end = speculator(config().min_silence(Duration::ZERO));
    word_end.observe(ms(0), &SttEvent::SpeechStarted);
    word_end.observe(ms(100), &partial("what time is it", 12));
    assert_eq!(
        word_end.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start("what time is")]
    );
}

#[test]
fn a_stable_prefix_past_the_text_or_inside_a_character_is_clamped() {
    let mut past = speculator(config().min_silence(Duration::ZERO));
    past.observe(ms(0), &SttEvent::SpeechStarted);
    past.observe(ms(100), &partial("hello there", 99));
    assert_eq!(
        past.observe(ms(500), &SttEvent::SpeechStopped),
        vec![start("hello there")]
    );

    let text = "un café noir";
    let inside_e_acute = text.find('é').map(|i| i + 1).unwrap_or_default();
    let mut inside = speculator(config().min_silence(Duration::ZERO));
    inside.observe(ms(0), &SttEvent::SpeechStarted);
    inside.observe(ms(100), &partial(text, inside_e_acute));
    assert_eq!(
        inside.observe(ms(500), &SttEvent::SpeechStopped),
        vec![],
        "\"un caf\" has one complete word, under the minimum of two"
    );
}

#[test]
fn one_speculation_is_in_flight_at_a_time() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(4))?;
    assert_eq!(s.in_flight(), Some(SpecId(4)));
    assert!(s.tick(ms(5_000)).is_empty());
    assert!(
        s.observe(ms(5_001), &SttEvent::EndOfTurnHint { p: 1.0 })
            .is_empty()
    );
    Ok(())
}

#[test]
fn starting_without_a_pending_speculation_is_refused() {
    let mut s = speculator(config());
    assert!(matches!(
        s.start(ms(0), SpecId(0)),
        Err(Error::InvalidTransition(_))
    ));
    heard(&mut s, QUESTION);
    assert!(matches!(
        s.start(ms(100), SpecId(0)),
        Err(Error::InvalidTransition(_))
    ));
}

#[test]
fn speech_resuming_discards_the_speculation_and_needs_a_fresh_pause() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    assert!(s.mid_output(SpecId(0), &delta("It is ")).is_ok());
    assert_eq!(
        s.observe(ms(800), &SttEvent::SpeechStarted),
        vec![SpeculationAction::Discard(SpecId(0))]
    );
    assert_eq!(s.in_flight(), None);
    assert!(
        s.tick(ms(5_000)).is_empty(),
        "the old pause no longer counts"
    );
    let stats = s.stats();
    assert_eq!(
        (stats.started, stats.discards, stats.wasted_tokens),
        (1, 1, 1)
    );
    Ok(())
}

#[test]
fn a_changed_stable_text_discards_and_may_restart_in_the_same_pause() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, "what time", SpecId(0))?;
    assert_eq!(
        s.observe(ms(750), &stable(QUESTION)),
        vec![SpeculationAction::Discard(SpecId(0)), start(QUESTION)]
    );
    s.start(ms(750), SpecId(1))?;
    assert_eq!(s.in_flight(), Some(SpecId(1)));
    let stats = s.stats();
    assert_eq!((stats.started, stats.retries, stats.discards), (2, 1, 1));
    Ok(())
}

#[test]
fn punctuation_or_case_in_a_later_partial_keeps_the_speculation() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    assert!(s.observe(ms(750), &stable("What time is it?")).is_empty());
    assert_eq!(s.in_flight(), Some(SpecId(0)));
    Ok(())
}

#[test]
fn a_revision_inside_the_speculated_text_discards_it() -> Result<(), Error> {
    let mut at_end = speculator(config());
    speculating(&mut at_end, QUESTION, SpecId(0))?;
    assert!(
        at_end
            .observe(
                ms(750),
                &SttEvent::Revision {
                    replaces_from: QUESTION.len()
                }
            )
            .is_empty()
    );
    assert_eq!(at_end.in_flight(), Some(SpecId(0)));

    let mut inside = speculator(config());
    speculating(&mut inside, QUESTION, SpecId(0))?;
    assert_eq!(
        inside.observe(
            ms(750),
            &SttEvent::Revision {
                replaces_from: QUESTION.len() - 1
            }
        ),
        vec![SpeculationAction::Discard(SpecId(0))]
    );
    Ok(())
}

fn long_turn(spoken_for: Duration) -> Vec<SpeculationAction> {
    let mut s = speculator(config().min_silence(Duration::ZERO));
    s.observe(ms(0), &SttEvent::SpeechStarted);
    s.observe(ms(100), &stable(QUESTION));
    s.observe(spoken_for, &SttEvent::SpeechStopped)
}

#[test]
fn a_turn_longer_than_the_maximum_skips_speculation() {
    let max = Duration::from_secs(10);
    assert_eq!(
        long_turn(max - Duration::from_nanos(1)),
        vec![start(QUESTION)]
    );
    assert_eq!(long_turn(max), vec![start(QUESTION)]);
    assert!(long_turn(max + Duration::from_nanos(1)).is_empty());
}

fn speculations_allowed(max_retries: u32) -> Result<u64, Error> {
    let mut s = speculator(
        config()
            .max_retries(max_retries)
            .min_silence(Duration::ZERO),
    );
    s.observe(ms(0), &SttEvent::SpeechStarted);
    let words = ["one", "two", "three", "four", "five", "six"];
    let mut spec = 0;
    for n in 2..=words.len() {
        let text = words[..n].join(" ");
        let at = ms(100 * n as u64);
        s.observe(at, &stable(&text));
        let actions = s.observe(at, &SttEvent::SpeechStopped);
        if actions.contains(&start(&text)) {
            s.start(at, SpecId(spec))?;
            spec += 1;
        }
        s.observe(at + ms(10), &SttEvent::SpeechStarted);
    }
    Ok(s.stats().started)
}

#[test]
fn at_most_max_retries_speculations_start_in_a_turn() -> Result<(), Error> {
    assert_eq!(speculations_allowed(0)?, 0);
    assert_eq!(speculations_allowed(1)?, 1);
    assert_eq!(speculations_allowed(2)?, 2);
    assert_eq!(speculations_allowed(3)?, 3);
    assert_eq!(speculations_allowed(5)?, 5);
    assert_eq!(speculations_allowed(6)?, 5, "only five pauses were offered");
    Ok(())
}

#[test]
fn the_retry_cap_resets_with_each_turn() -> Result<(), Error> {
    let mut s = speculator(config().max_retries(1));
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.end_of_turn(ms(900), QUESTION)?;
    s.mid_output(SpecId(0), &done(0))?;
    speculating(&mut s, QUESTION, SpecId(1))?;
    assert_eq!(s.stats().retries, 0);
    Ok(())
}

#[test]
fn speculative_output_stays_private_until_promotion() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    assert_eq!(s.mid_output(SpecId(0), &delta("It is "))?, vec![]);
    assert_eq!(s.mid_output(SpecId(0), &delta("noon."))?, vec![]);
    assert_eq!(s.mid_output(SpecId(0), &done(2))?, vec![]);
    Ok(())
}

#[test]
fn a_final_after_the_speculation_ended_promotes_all_of_it() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.mid_output(SpecId(0), &delta("It is "))?;
    s.mid_output(SpecId(0), &delta("noon."))?;
    s.mid_output(SpecId(0), &done(2))?;
    assert_eq!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote {
            spec_id: SpecId(0),
            tts: vec![tts_text("It is "), tts_text("noon."), TtsInput::Flush],
        }
    );
    assert_eq!(s.mid_output(SpecId(0), &delta("late"))?, vec![]);
    Ok(())
}

#[test]
fn a_final_during_the_speculation_promotes_the_buffer_and_the_rest_streams_live()
-> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.mid_output(SpecId(0), &delta("It is "))?;
    assert_eq!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote {
            spec_id: SpecId(0),
            tts: vec![tts_text("It is ")],
        }
    );
    assert_eq!(
        s.mid_output(SpecId(0), &delta("noon."))?,
        vec![tts_text("noon.")]
    );
    assert_eq!(s.mid_output(SpecId(0), &done(2))?, vec![TtsInput::Flush]);
    assert_eq!(s.mid_output(SpecId(0), &delta("late"))?, vec![]);
    Ok(())
}

#[test]
fn a_final_before_any_speculative_output_promotes_an_empty_buffer() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    assert_eq!(
        s.end_of_turn(ms(701), QUESTION)?,
        SpeculationOutcome::Promote {
            spec_id: SpecId(0),
            tts: vec![],
        }
    );
    assert_eq!(
        s.mid_output(SpecId(0), &delta("It is "))?,
        vec![tts_text("It is ")]
    );
    Ok(())
}

#[test]
fn a_final_with_other_case_punctuation_or_spacing_promotes() -> Result<(), Error> {
    for final_text in [
        "What time is it?",
        "what time is it.",
        "  what   time is it  ",
        "What, time is it!",
    ] {
        let mut s = speculator(config());
        speculating(&mut s, QUESTION, SpecId(0))?;
        assert!(
            matches!(
                s.end_of_turn(ms(900), final_text)?,
                SpeculationOutcome::Promote { .. }
            ),
            "{final_text:?}"
        );
    }
    Ok(())
}

#[test]
fn a_changed_final_cancels_and_restarts_on_the_final_text() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.mid_output(SpecId(0), &delta("It is "))?;
    s.mid_output(SpecId(0), &delta("noon."))?;
    let changed = "what time is it in Paris";
    assert_eq!(
        s.end_of_turn(ms(900), changed)?,
        SpeculationOutcome::Restart {
            cancel: Some(SpecId(0)),
            input: final_input(changed),
        }
    );
    assert_eq!(s.mid_output(SpecId(0), &delta("late"))?, vec![]);
    let stats = s.stats();
    assert_eq!((stats.hits, stats.discards, stats.wasted_tokens), (0, 1, 2));
    Ok(())
}

fn outcome_with_tolerance(max_edit_distance: f32) -> Result<SpeculationOutcome, Error> {
    let mut s = speculator(config().max_edit_distance(max_edit_distance));
    speculating(&mut s, "abcde fghi", SpecId(0))?;
    s.end_of_turn(ms(900), "abcde fghx")
}

#[test]
fn the_edit_distance_tolerance_is_inclusive() -> Result<(), Error> {
    let one_in_ten = 1.0_f32 / 10.0;
    assert!(matches!(
        outcome_with_tolerance(one_in_ten)?,
        SpeculationOutcome::Promote { .. }
    ));
    assert!(matches!(
        outcome_with_tolerance(one_in_ten.next_up())?,
        SpeculationOutcome::Promote { .. }
    ));
    assert!(matches!(
        outcome_with_tolerance(one_in_ten.next_down())?,
        SpeculationOutcome::Restart { .. }
    ));
    assert!(matches!(
        outcome_with_tolerance(f32::NAN)?,
        SpeculationOutcome::Restart { .. }
    ));
    Ok(())
}

#[test]
fn a_final_without_a_speculation_starts_a_normal_request() -> Result<(), Error> {
    let mut s = speculator(config());
    heard(&mut s, QUESTION);
    assert_eq!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Restart {
            cancel: None,
            input: final_input(QUESTION),
        }
    );

    let mut pending = speculator(config());
    heard(&mut pending, QUESTION);
    pending.observe(ms(500), &SttEvent::SpeechStopped);
    assert_eq!(pending.tick(ms(700)), vec![start(QUESTION)]);
    assert_eq!(
        pending.end_of_turn(ms(701), QUESTION)?,
        SpeculationOutcome::Restart {
            cancel: None,
            input: final_input(QUESTION),
        }
    );
    assert!(matches!(
        pending.start(ms(702), SpecId(0)),
        Err(Error::InvalidTransition(_))
    ));
    assert_eq!(pending.stats(), SpeculationStats::default());
    Ok(())
}

#[test]
fn a_speculation_that_failed_or_called_a_tool_is_not_promoted() -> Result<(), Error> {
    let mut failed = speculator(config());
    speculating(&mut failed, QUESTION, SpecId(0))?;
    failed.mid_output(SpecId(0), &delta("It is "))?;
    failed.mid_output(
        SpecId(0),
        &MidOutput::Error {
            message: "overloaded".into(),
        },
    )?;
    assert_eq!(
        failed.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Restart {
            cancel: Some(SpecId(0)),
            input: final_input(QUESTION),
        }
    );

    let mut tool = speculator(config());
    speculating(&mut tool, QUESTION, SpecId(0))?;
    tool.mid_output(
        SpecId(0),
        &MidOutput::ToolCall(ToolCall::new("1".into(), "clock".into(), "{}".into())),
    )?;
    assert!(matches!(
        tool.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Restart {
            cancel: Some(SpecId(0)),
            ..
        }
    ));
    Ok(())
}

#[test]
fn an_error_after_promotion_is_returned() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.end_of_turn(ms(900), QUESTION)?;
    assert_eq!(
        s.mid_output(
            SpecId(0),
            &MidOutput::Error {
                message: "overloaded".into()
            }
        ),
        Err(Error::Backend("overloaded".into()))
    );
    Ok(())
}

#[test]
fn wasted_tokens_take_the_larger_of_reported_usage_and_deltas_received() -> Result<(), Error> {
    let mut reported = speculator(config());
    speculating(&mut reported, QUESTION, SpecId(0))?;
    reported.mid_output(SpecId(0), &delta("It is "))?;
    reported.mid_output(SpecId(0), &delta("noon."))?;
    reported.mid_output(SpecId(0), &done(7))?;
    reported.end_of_turn(ms(900), "something else entirely")?;
    assert_eq!(reported.stats().wasted_tokens, 7);

    let mut unreported = speculator(config());
    speculating(&mut unreported, QUESTION, SpecId(0))?;
    unreported.mid_output(SpecId(0), &delta("It is "))?;
    unreported.mid_output(SpecId(0), &delta("noon."))?;
    unreported.mid_output(SpecId(0), &done(0))?;
    unreported.end_of_turn(ms(900), "something else entirely")?;
    assert_eq!(unreported.stats().wasted_tokens, 2);
    Ok(())
}

#[test]
fn late_output_of_a_discarded_speculation_is_ignored_and_not_counted() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    s.mid_output(SpecId(0), &delta("It is "))?;
    s.observe(ms(800), &SttEvent::SpeechStarted);
    assert_eq!(s.mid_output(SpecId(0), &delta("noon."))?, vec![]);
    assert_eq!(s.mid_output(SpecId(0), &done(9))?, vec![]);
    assert_eq!(s.stats().wasted_tokens, 1);
    assert_eq!(s.mid_output(SpecId(7), &delta("stray"))?, vec![]);
    Ok(())
}

#[test]
fn counters_are_exact_over_several_turns() -> Result<(), Error> {
    let mut s = speculator(config());

    speculating(&mut s, QUESTION, SpecId(0))?;
    s.mid_output(SpecId(0), &delta("It is noon."))?;
    s.end_of_turn(ms(900), QUESTION)?;
    s.mid_output(SpecId(0), &done(1))?;

    speculating(&mut s, "where is it", SpecId(1))?;
    s.mid_output(SpecId(1), &delta("In "))?;
    s.mid_output(SpecId(1), &delta("Paris."))?;
    s.end_of_turn(ms(1_000), "where is the station")?;

    speculating(&mut s, "thank you", SpecId(2))?;
    s.end_of_turn(ms(750), "Thank you.")?;

    let stats = s.stats();
    assert_eq!(stats.started, 3);
    assert_eq!(stats.retries, 0);
    assert_eq!(stats.hits, 2);
    assert_eq!(stats.discards, 1);
    assert_eq!(stats.wasted_tokens, 2);
    assert_eq!(stats.saved, ms(200) + ms(50));
    Ok(())
}

fn final_outcome(speculated: &str, final_text: &str) -> Result<SpeculationOutcome, Error> {
    let mut s = speculator(config());
    speculating(&mut s, speculated, SpecId(0))?;
    s.end_of_turn(ms(900), final_text)
}

#[test]
fn symbols_inside_words_are_part_of_the_match() -> Result<(), Error> {
    for (speculated, final_text) in [
        ("what is 3.5", "what is 35"),
        ("send 1,000 dollars", "send 1000 dollars"),
        ("set it to -5", "set it to 5"),
        ("do you know C++", "do you know C"),
        ("it costs $5", "it costs 5"),
    ] {
        for (a, b) in [(speculated, final_text), (final_text, speculated)] {
            assert!(
                matches!(final_outcome(a, b)?, SpeculationOutcome::Restart { .. }),
                "{a:?} then {b:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn sentence_punctuation_and_quotes_at_word_edges_are_ignored() -> Result<(), Error> {
    for (speculated, final_text) in [
        ("what is 3.5", "What is 3.5?"),
        ("send 1,000 dollars", "Send 1,000 dollars."),
        ("set it to -5", "Set it to -5!"),
        ("do you know C++", "Do you know C++?"),
        ("it costs $5", "It costs $5..."),
        ("say hello", "Say \"hello\"."),
        ("say hello okay", "Say \u{201c}hello\u{201d}; okay:"),
    ] {
        assert!(
            matches!(
                final_outcome(speculated, final_text)?,
                SpeculationOutcome::Promote { .. }
            ),
            "{final_text:?}"
        );
    }
    Ok(())
}

#[test]
fn a_later_partial_that_changes_a_symbol_discards_the_speculation() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, "what is 3.5", SpecId(0))?;
    assert_eq!(
        s.observe(ms(750), &stable("what is 35")),
        vec![SpeculationAction::Discard(SpecId(0)), start("what is 35")]
    );
    Ok(())
}

fn tool_call() -> MidOutput {
    MidOutput::ToolCall(ToolCall::new("1".into(), "clock".into(), "{}".into()))
}

fn audio() -> MidOutput {
    MidOutput::AudioFrame {
        frame: AudioFrame::new(vec![0.0; 160], 16_000),
    }
}

#[test]
fn non_text_output_after_promotion_is_refused_not_dropped() -> Result<(), Error> {
    for output in [tool_call(), audio()] {
        let mut s = speculator(config());
        speculating(&mut s, QUESTION, SpecId(0))?;
        s.mid_output(SpecId(0), &delta("It is "))?;
        assert!(matches!(
            s.end_of_turn(ms(900), QUESTION)?,
            SpeculationOutcome::Promote { .. }
        ));
        assert!(
            matches!(s.mid_output(SpecId(0), &output), Err(Error::Unsupported(_))),
            "{output:?}"
        );
        assert_eq!(s.mid_output(SpecId(0), &delta("noon."))?, vec![]);
    }
    Ok(())
}

#[test]
fn a_speculation_that_emitted_audio_is_not_promoted() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SpecId(0))?;
    assert_eq!(s.mid_output(SpecId(0), &audio())?, vec![]);
    assert!(matches!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Restart {
            cancel: Some(SpecId(0)),
            ..
        }
    ));
    Ok(())
}

fn start_announced(text: &str) -> Speculator {
    let mut s = speculator(config());
    heard(&mut s, text);
    s.observe(ms(500), &SttEvent::SpeechStopped);
    assert_eq!(s.tick(ms(700)), vec![start(text)]);
    s
}

#[test]
fn a_changed_stable_text_replaces_an_announced_start() -> Result<(), Error> {
    let mut s = start_announced("what time");
    assert_eq!(s.observe(ms(750), &stable(QUESTION)), vec![start(QUESTION)]);
    assert_eq!(
        s.start(ms(750), SpecId(0))?,
        MidInput::UserText {
            kind: TextKind::Partial,
            text: QUESTION.into(),
            speculative: true,
        }
    );
    Ok(())
}

#[test]
fn an_announced_start_is_withdrawn_when_the_stable_text_no_longer_qualifies() {
    let mut s = start_announced(QUESTION);
    assert_eq!(s.observe(ms(750), &partial(QUESTION, 4)), vec![]);
    assert!(matches!(
        s.start(ms(750), SpecId(0)),
        Err(Error::InvalidTransition(_))
    ));

    let mut revised = start_announced(QUESTION);
    assert_eq!(
        revised.observe(ms(750), &SttEvent::Revision { replaces_from: 5 }),
        vec![]
    );
    assert!(matches!(
        revised.start(ms(750), SpecId(0)),
        Err(Error::InvalidTransition(_))
    ));
}
