use std::time::Duration;

use futures::StreamExt;
use futures::executor::block_on;
use futures::stream;
use proptest::prelude::*;
use voco_core::{
    AudioFrame, CancelToken, Capabilities, Conversation, Error, Event, MidOutput, ScriptedTts,
    SpecId, SpeculationAction, SpeculationConfig, SpeculationOutcome, Speculator, SttEvent, Tts,
    TtsInput, TtsOutput, TtsRoute, TurnId, Usage,
};

const QUESTION: &str = "what time is it";
const SPEC: SpecId = SpecId(0);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn config() -> SpeculationConfig {
    SpeculationConfig::default()
        .enabled(true)
        .min_silence(ms(200))
        .speculative_tts(true)
}

fn speculator(config: SpeculationConfig) -> Speculator {
    Speculator::new(
        config,
        &Capabilities::default()
            .takes_text(true)
            .emits_text(true)
            .can_speculate(true),
    )
}

fn stable(text: &str) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len: text.len(),
    }
}

fn speculating(s: &mut Speculator, text: &str, spec: SpecId) -> Result<(), Error> {
    s.observe(ms(0), &SttEvent::SpeechStarted);
    s.observe(ms(100), &stable(text));
    s.observe(ms(500), &SttEvent::SpeechStopped);
    assert_eq!(
        s.tick(ms(700)),
        vec![SpeculationAction::Start { text: text.into() }]
    );
    s.start(ms(700), spec)?;
    Ok(())
}

fn delta(text: &str) -> MidOutput {
    MidOutput::TextDelta { text: text.into() }
}

fn done(tokens: u64) -> MidOutput {
    MidOutput::Done {
        usage: Usage::new(0, tokens),
    }
}

fn text(delta: &str) -> TtsInput {
    TtsInput::Text {
        delta: delta.into(),
    }
}

fn audio(samples: usize, rate: u32, range: std::ops::Range<usize>) -> TtsOutput {
    TtsOutput::Audio {
        frame: AudioFrame::new(vec![0.25; samples], rate),
        covers_text_range: range,
    }
}

fn hundred_ms(index: usize) -> TtsOutput {
    audio(100, 1_000, index * 4..index * 4 + 4)
}

fn run_tts(inputs: Vec<TtsInput>) -> Vec<TtsOutput> {
    let events = inputs
        .into_iter()
        .enumerate()
        .map(|(seq, kind)| Event::new(TurnId(0), seq as u64, kind));
    let output = ScriptedTts::new().run(stream::iter(events).boxed(), CancelToken::new());
    block_on(output.collect::<Vec<_>>())
        .into_iter()
        .map(|event| event.map(|event| event.kind))
        .collect::<Result<_, _>>()
        .unwrap_or_default()
}

fn route_all(s: &mut Speculator, outputs: &[TtsOutput]) -> Result<Vec<TtsRoute>, Error> {
    outputs
        .iter()
        .map(|output| s.tts_output(SPEC, output))
        .collect()
}

fn private_tts_inputs(s: &mut Speculator, outputs: &[MidOutput]) -> Result<Vec<TtsInput>, Error> {
    let mut inputs = Vec::new();
    for output in outputs {
        inputs.extend(s.mid_output(SPEC, output)?);
    }
    Ok(inputs)
}

#[test]
fn off_by_default_changes_nothing() -> Result<(), Error> {
    let defaults = SpeculationConfig::default();
    assert!(!defaults.speculative_tts);
    assert_eq!(defaults.speculative_audio_cap, Duration::from_secs(10));
    let mut s = speculator(config().speculative_tts(false));
    speculating(&mut s, QUESTION, SPEC)?;
    assert_eq!(s.mid_output(SPEC, &delta("It is "))?, vec![]);
    assert_eq!(s.mid_output(SPEC, &done(1))?, vec![]);
    assert_eq!(s.tts_output(SPEC, &hundred_ms(0))?, TtsRoute::Ignored);
    assert!(matches!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote { ref tts, .. } if *tts == vec![text("It is "), TtsInput::Flush]
    ));
    assert!(s.take_promoted_tts().is_none());
    assert_eq!(s.stats().wasted_audio_samples, 0);
    assert_eq!(s.stats().wasted_audio, Duration::ZERO);
    Ok(())
}

#[test]
fn a_matching_final_releases_exactly_the_buffered_audio_without_regeneration() -> Result<(), Error>
{
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SPEC)?;
    let sent = private_tts_inputs(&mut s, &[delta("It is "), delta("noon."), done(2)])?;
    assert_eq!(sent, vec![text("It is "), text("noon."), TtsInput::Flush]);
    let produced = run_tts(sent);
    assert_eq!(produced.len(), 3);
    assert!(
        route_all(&mut s, &produced)?
            .iter()
            .all(|route| *route == TtsRoute::Held)
    );
    assert_eq!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote {
            spec_id: SPEC,
            tts: vec![],
        }
    );
    let promoted = s.take_promoted_tts().ok_or(Error::Cancelled)?;
    assert_eq!(promoted.audio, produced);
    assert!(promoted.continues);
    assert!(s.take_promoted_tts().is_none());
    let stats = s.stats();
    assert_eq!(
        (stats.hits, stats.wasted_audio_samples, stats.wasted_audio),
        (1, 0, Duration::ZERO)
    );
    Ok(())
}

#[test]
fn audio_after_promotion_flows_through_in_order() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SPEC)?;
    let first = private_tts_inputs(&mut s, &[delta("It is ")])?;
    let early = run_tts(first);
    route_all(&mut s, &early)?;
    assert!(matches!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote { .. }
    ));
    let promoted = s.take_promoted_tts().ok_or(Error::Cancelled)?;
    assert_eq!(promoted.audio, early);
    assert_eq!(s.mid_output(SPEC, &delta("noon."))?, vec![text("noon.")]);
    assert_eq!(s.mid_output(SPEC, &done(2))?, vec![TtsInput::Flush]);
    let late = audio(16, 16_000, 6..11);
    assert_eq!(
        s.tts_output(SPEC, &late)?,
        TtsRoute::Pass(late.clone()),
        "audio after promotion is played"
    );
    assert_eq!(
        s.tts_output(SPEC, &TtsOutput::Done)?,
        TtsRoute::Pass(TtsOutput::Done)
    );
    assert_eq!(s.tts_output(SPEC, &late)?, TtsRoute::Ignored);
    Ok(())
}

#[test]
fn a_changed_final_drops_the_audio_and_restarts_with_exact_waste() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SPEC)?;
    let sent = private_tts_inputs(&mut s, &[delta("It is "), delta("noon.")])?;
    let produced = run_tts(sent);
    route_all(&mut s, &produced)?;
    let outcome = s.end_of_turn(ms(900), "what time is it in Paris")?;
    assert!(matches!(
        outcome,
        SpeculationOutcome::Restart {
            cancel: Some(SPEC),
            ..
        }
    ));
    assert!(s.take_promoted_tts().is_none());
    assert_eq!(s.tts_output(SPEC, &hundred_ms(9))?, TtsRoute::Ignored);
    let stats = s.stats();
    assert_eq!((stats.discards, stats.hits), (1, 0));
    assert_eq!(stats.wasted_audio_samples, 11 * 16);
    assert_eq!(stats.wasted_audio, ms(11));
    Ok(())
}

#[test]
fn resumed_speech_discards_and_counts_the_audio() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SPEC)?;
    s.mid_output(SPEC, &delta("It is "))?;
    s.tts_output(SPEC, &hundred_ms(0))?;
    s.tts_output(SPEC, &hundred_ms(1))?;
    let actions = s.observe(ms(800), &SttEvent::SpeechStarted);
    assert_eq!(actions, vec![SpeculationAction::Discard(SPEC)]);
    let stats = s.stats();
    assert_eq!(stats.wasted_audio_samples, 200);
    assert_eq!(stats.wasted_audio, ms(200));
    assert_eq!(s.tts_output(SPEC, &hundred_ms(2))?, TtsRoute::Ignored);
    assert_eq!(s.stats().wasted_audio_samples, 200);
    Ok(())
}

#[test]
fn a_long_turn_never_starts_speculative_tts() -> Result<(), Error> {
    let mut s = speculator(config().min_silence(Duration::ZERO));
    s.observe(ms(0), &SttEvent::SpeechStarted);
    s.observe(ms(100), &stable(QUESTION));
    let late = Duration::from_secs(10) + Duration::from_nanos(1);
    assert!(s.observe(late, &SttEvent::SpeechStopped).is_empty());
    assert_eq!(s.in_flight(), None);
    assert_eq!(s.mid_output(SPEC, &delta("It is "))?, vec![]);
    assert_eq!(s.tts_output(SPEC, &hundred_ms(0))?, TtsRoute::Ignored);
    assert!(matches!(
        s.end_of_turn(late, QUESTION)?,
        SpeculationOutcome::Restart { cancel: None, .. }
    ));
    assert!(s.take_promoted_tts().is_none());
    assert_eq!(s.stats().started, 0);
    Ok(())
}

fn fill(cap: Duration, frames: usize) -> Result<Vec<TtsRoute>, Error> {
    let mut s = speculator(config().speculative_audio_cap(cap));
    speculating(&mut s, QUESTION, SPEC)?;
    (0..frames)
        .map(|index| s.tts_output(SPEC, &hundred_ms(index)))
        .collect()
}

#[test]
fn the_buffer_cap_is_inclusive() -> Result<(), Error> {
    let held = TtsRoute::Held;
    assert_eq!(fill(ms(300), 3)?, vec![held.clone(); 3]);
    assert_eq!(fill(ms(300), 4)?[3], TtsRoute::Full);
    assert_eq!(fill(ms(299), 3)?[2], TtsRoute::Full);
    assert_eq!(fill(ms(299), 3)?[..2], [held.clone(), held.clone()]);
    assert_eq!(fill(ms(301), 3)?, vec![held.clone(); 3]);
    assert_eq!(fill(ms(301), 4)?[3], TtsRoute::Full);
    assert_eq!(fill(Duration::ZERO, 1)?, vec![TtsRoute::Full]);
    Ok(())
}

#[test]
fn a_full_buffer_stops_the_private_tts_and_promotion_regenerates_the_text() -> Result<(), Error> {
    let mut s = speculator(config().speculative_audio_cap(ms(200)));
    speculating(&mut s, QUESTION, SPEC)?;
    s.mid_output(SPEC, &delta("It is "))?;
    s.mid_output(SPEC, &delta("noon."))?;
    s.mid_output(SPEC, &done(2))?;
    assert_eq!(s.tts_output(SPEC, &hundred_ms(0))?, TtsRoute::Held);
    assert_eq!(s.tts_output(SPEC, &hundred_ms(1))?, TtsRoute::Held);
    assert_eq!(s.tts_output(SPEC, &hundred_ms(2))?, TtsRoute::Full);
    assert_eq!(s.tts_output(SPEC, &hundred_ms(3))?, TtsRoute::Full);
    assert_eq!(
        s.end_of_turn(ms(900), QUESTION)?,
        SpeculationOutcome::Promote {
            spec_id: SPEC,
            tts: vec![text("It is "), text("noon."), TtsInput::Flush],
        }
    );
    let promoted = s.take_promoted_tts().ok_or(Error::Cancelled)?;
    assert!(promoted.audio.is_empty());
    assert!(!promoted.continues);
    let stats = s.stats();
    assert_eq!(stats.hits, 1);
    assert_eq!(stats.wasted_audio_samples, 300);
    assert_eq!(stats.wasted_audio, ms(300));
    assert_eq!(s.tts_output(SPEC, &hundred_ms(4))?, TtsRoute::Ignored);
    Ok(())
}

#[test]
fn done_markers_cost_nothing_against_the_cap() -> Result<(), Error> {
    let mut s = speculator(config().speculative_audio_cap(ms(100)));
    speculating(&mut s, QUESTION, SPEC)?;
    assert_eq!(s.tts_output(SPEC, &hundred_ms(0))?, TtsRoute::Held);
    assert_eq!(s.tts_output(SPEC, &TtsOutput::Done)?, TtsRoute::Held);
    Ok(())
}

#[test]
fn a_zero_sample_rate_is_refused() -> Result<(), Error> {
    let mut s = speculator(config());
    speculating(&mut s, QUESTION, SPEC)?;
    assert!(matches!(
        s.tts_output(SPEC, &audio(4, 0, 0..1)),
        Err(Error::Unsupported(_))
    ));
    assert_eq!(s.tts_output(SPEC, &hundred_ms(0))?, TtsRoute::Held);
    Ok(())
}

#[test]
fn a_frame_duration_is_exact_at_other_rates() -> Result<(), Error> {
    let mut s = speculator(config().speculative_audio_cap(ms(20)));
    speculating(&mut s, QUESTION, SPEC)?;
    assert_eq!(
        s.tts_output(SPEC, &audio(320, 16_000, 0..1))?,
        TtsRoute::Held
    );
    assert_eq!(s.tts_output(SPEC, &audio(1, 16_000, 1..2))?, TtsRoute::Full);
    Ok(())
}

#[test]
fn waste_adds_up_over_several_speculations() -> Result<(), Error> {
    let mut s = speculator(config().min_silence(Duration::ZERO));
    for (round, id) in [SpecId(0), SpecId(1), SpecId(2)].into_iter().enumerate() {
        let base = ms(10_000 * round as u64);
        s.observe(base, &SttEvent::SpeechStarted);
        s.observe(base + ms(100), &stable(QUESTION));
        s.observe(base + ms(500), &SttEvent::SpeechStopped);
        s.start(base + ms(500), id)?;
        for index in 0..=round {
            s.tts_output(id, &hundred_ms(index))?;
        }
        if round < 2 {
            s.end_of_turn(base + ms(900), "something else entirely")?;
        } else {
            s.end_of_turn(base + ms(900), QUESTION)?;
        }
    }
    let stats = s.stats();
    assert_eq!((stats.hits, stats.discards), (1, 2));
    assert_eq!(stats.wasted_audio_samples, 100 + 200);
    assert_eq!(stats.wasted_audio, ms(300));
    Ok(())
}

#[test]
fn the_conversation_does_not_support_speculative_tts_yet() {
    let caps = Capabilities::default()
        .takes_text(true)
        .emits_text(true)
        .can_speculate(true);
    let conversation = Conversation::new().with_speculation(config(), &caps);
    assert_eq!(
        conversation.speculation_config().map(|c| c.speculative_tts),
        Some(false)
    );
}

fn scripted_run(
    frames: &[usize],
    promote_at: Option<usize>,
    cap: Duration,
) -> Result<(Vec<TtsOutput>, Vec<TtsOutput>, bool), TestCaseError> {
    let mut s = speculator(config().speculative_audio_cap(cap));
    prop_assert!(speculating(&mut s, QUESTION, SPEC).is_ok());
    let (mut played, mut sent, mut full) = (Vec::new(), Vec::new(), false);
    let mut promoted = false;
    for (index, samples) in frames.iter().enumerate() {
        if promote_at == Some(index) {
            let outcome = s.end_of_turn(ms(900), QUESTION);
            let hit = matches!(outcome, Ok(SpeculationOutcome::Promote { .. }));
            prop_assert!(hit);
            promoted = true;
            played.extend(
                s.take_promoted_tts()
                    .map(|release| release.audio)
                    .unwrap_or_default(),
            );
        }
        let frame = audio(*samples, 1_000, index..index + 1);
        sent.push(frame.clone());
        match s.tts_output(SPEC, &frame) {
            Ok(TtsRoute::Held) => prop_assert!(!promoted),
            Ok(TtsRoute::Pass(out)) => {
                prop_assert!(promoted);
                played.push(out);
            }
            Ok(TtsRoute::Full) => full = true,
            Ok(_) => {}
            Err(error) => prop_assert!(false, "unexpected {error}"),
        }
        prop_assert!(promoted || played.is_empty());
    }
    Ok((played, sent, full))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn nothing_is_played_before_promotion(
        frames in proptest::collection::vec(1usize..400, 0..12),
        cap_ms in 0u64..2_000,
    ) {
        let (played, _, _) = scripted_run(&frames, None, ms(cap_ms))?;
        prop_assert!(played.is_empty());
    }

    #[test]
    fn promotion_plays_every_frame_once_in_order_when_nothing_overflowed(
        frames in proptest::collection::vec(1usize..400, 1..12),
        promote_at in 0usize..12,
    ) {
        let promote_at = promote_at % frames.len();
        let (played, sent, full) =
            scripted_run(&frames, Some(promote_at), Duration::from_secs(3_600))?;
        prop_assert!(!full);
        prop_assert_eq!(played, sent);
    }

    #[test]
    fn an_overflowed_buffer_plays_nothing(
        frames in proptest::collection::vec(1usize..400, 1..12),
        promote_at in 0usize..12,
        cap_ms in 0u64..800,
    ) {
        let promote_at = promote_at % frames.len();
        let (played, sent, full) = scripted_run(&frames, Some(promote_at), ms(cap_ms))?;
        if full {
            prop_assert!(played.is_empty());
        } else {
            prop_assert_eq!(played, sent);
        }
    }
}
