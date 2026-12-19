use std::time::Duration;

use futures::executor::block_on;
use voco_core::{
    BenchTurn, BenchmarkOptions, BenchmarkRun, Error, ManualClock, Mark, MidInput, ScriptedMid,
    ScriptedTts, SpeculationConfig, StageDelays, SttEvent, run_benchmark_with,
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn partial(text: &str) -> SttEvent {
    SttEvent::Partial {
        text: text.into(),
        stable_prefix_len: text.len(),
    }
}

fn final_event(text: &str) -> SttEvent {
    SttEvent::Final {
        text: text.into(),
        start_ms: 0,
        end_ms: 800,
    }
}

fn delays() -> StageDelays {
    StageDelays::default()
        .endpointing(ms(300))
        .stt_final(ms(40))
        .mid_first_token(ms(250))
        .tts_first_audio(ms(120))
        .output(ms(20))
}

fn long_turn(speech_ms: u64) -> BenchTurn {
    let script = vec![
        SttEvent::SpeechStarted,
        partial("what time is it"),
        SttEvent::SpeechStopped,
        final_event("what time is it"),
    ];
    BenchTurn::new(script, delays()).event_times(vec![ms(0), ms(0), ms(speech_ms), ms(speech_ms)])
}

fn speculating(cap_ms: u64) -> BenchmarkOptions {
    BenchmarkOptions::default().speculation(
        SpeculationConfig::default()
            .enabled(true)
            .max_speech_duration(ms(cap_ms)),
    )
}

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into()]
}

fn run(
    turns: &[BenchTurn],
    mid: &ScriptedMid,
    options: &BenchmarkOptions,
) -> Result<BenchmarkRun, Error> {
    block_on(run_benchmark_with(
        turns,
        mid,
        &ScriptedTts::new(),
        &ManualClock::new(),
        options,
    ))
}

fn started(run: &BenchmarkRun) -> Result<u32, Error> {
    let stats = run
        .speculation
        .as_ref()
        .ok_or(Error::Backend("no stats".into()))?;
    Ok(stats.started.try_into().unwrap_or(u32::MAX))
}

#[test]
fn a_speculation_at_exactly_the_cap_still_starts() -> Result<(), Error> {
    let run = run(
        &[long_turn(800)],
        &ScriptedMid::new(reply),
        &speculating(1000),
    )?;
    assert_eq!(started(&run)?, 1);
    assert_eq!(run.traces[0].mark(Mark::SpeechEnd), Some(ms(800)));
    assert_eq!(run.traces[0].mark(Mark::SpeculationStart), Some(ms(1000)));
    assert_eq!(run.traces[0].mark(Mark::EndpointDecision), Some(ms(1100)));
    Ok(())
}

#[test]
fn a_speculation_one_nanosecond_past_the_cap_is_skipped() -> Result<(), Error> {
    let options = BenchmarkOptions::default().speculation(
        SpeculationConfig::default()
            .enabled(true)
            .max_speech_duration(ms(1000) - Duration::from_nanos(1)),
    );
    let run = run(&[long_turn(800)], &ScriptedMid::new(reply), &options)?;
    assert_eq!(started(&run)?, 0);
    assert_eq!(run.traces[0].mark(Mark::SpeculationStart), None);
    assert_eq!(run.traces[0].mark(Mark::MidRequest), Some(ms(1140)));
    Ok(())
}

#[test]
fn a_speculation_just_under_the_cap_starts() -> Result<(), Error> {
    let run = run(
        &[long_turn(800)],
        &ScriptedMid::new(reply),
        &speculating(1001),
    )?;
    assert_eq!(started(&run)?, 1);
    Ok(())
}

#[test]
fn a_short_turn_is_unchanged_by_the_cap() -> Result<(), Error> {
    let first = run(&[long_turn(0)], &ScriptedMid::new(reply), &speculating(1))?;
    assert_eq!(started(&first)?, 0);
    let run = run(&[long_turn(0)], &ScriptedMid::new(reply), &speculating(200))?;
    assert_eq!(started(&run)?, 1);
    Ok(())
}

#[test]
fn the_speech_end_follows_the_scripted_stop_without_speculation() -> Result<(), Error> {
    let run = run(
        &[long_turn(800)],
        &ScriptedMid::new(reply),
        &BenchmarkOptions::default(),
    )?;
    assert_eq!(run.traces[0].mark(Mark::SpeechEnd), Some(ms(800)));
    assert_eq!(run.traces[0].mark(Mark::EndpointDecision), Some(ms(1100)));
    Ok(())
}

fn two_finals() -> BenchTurn {
    let script = vec![
        SttEvent::SpeechStarted,
        partial("what time"),
        final_event("what time"),
        partial("is it"),
        final_event("is it"),
        SttEvent::SpeechStopped,
    ];
    BenchTurn::new(script, delays())
}

fn final_requests(mid: &ScriptedMid) -> Vec<String> {
    mid.requests()
        .into_iter()
        .filter_map(|request| match request {
            MidInput::UserText {
                text,
                speculative: false,
                ..
            } => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
fn a_multi_final_turn_sends_the_same_requests_in_both_modes() -> Result<(), Error> {
    let off = ScriptedMid::new(reply);
    run(&[two_finals()], &off, &BenchmarkOptions::default())?;
    let on = ScriptedMid::new(reply);
    let options = BenchmarkOptions::default().speculation(
        SpeculationConfig::default()
            .enabled(true)
            .min_stable_words(99),
    );
    run(&[two_finals()], &on, &options)?;
    assert_eq!(final_requests(&off), vec!["what time", "is it"]);
    assert_eq!(final_requests(&on), final_requests(&off));
    Ok(())
}

#[test]
fn missing_times_repeat_the_last_and_earlier_ones_are_not_reordered() -> Result<(), Error> {
    let short = long_turn(0).event_times(vec![ms(0), ms(0), ms(800)]);
    let run_short = run(&[short], &ScriptedMid::new(reply), &speculating(1000))?;
    assert_eq!(run_short.traces[0].mark(Mark::SpeechEnd), Some(ms(800)));
    assert_eq!(started(&run_short)?, 1);

    let backwards = long_turn(0).event_times(vec![ms(0), ms(900), ms(800), ms(800)]);
    let run_back = run(&[backwards], &ScriptedMid::new(reply), &speculating(1100))?;
    assert_eq!(run_back.traces[0].mark(Mark::SpeechEnd), Some(ms(900)));
    assert_eq!(started(&run_back)?, 1);
    Ok(())
}

#[test]
fn a_late_event_after_the_stop_delays_the_speculation_past_the_cap() -> Result<(), Error> {
    let late = long_turn(0).event_times(vec![ms(0), ms(0), ms(800), ms(1500)]);
    let run = run(&[late], &ScriptedMid::new(reply), &speculating(1000))?;
    assert_eq!(started(&run)?, 0);
    Ok(())
}
