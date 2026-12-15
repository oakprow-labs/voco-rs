use std::time::Duration;

use futures::executor::block_on;
use voco_core::{
    BenchTurn, BenchmarkOptions, BenchmarkRun, Clock, EchoMid, Error, LatencyRow, ManualClock,
    Mark, Mid, ScriptedMid, ScriptedTts, SpeculationConfig, StageDelays, SttEvent, run_benchmark,
    run_benchmark_with,
};

const QUESTION: &str = "what time is it";
const CHANGED: &str = "what time is it in Paris";

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into(), ".".into()]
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

fn script(heard: &str, final_text: &str) -> Vec<SttEvent> {
    vec![
        SttEvent::SpeechStarted,
        partial(heard),
        final_event(final_text),
        SttEvent::SpeechStopped,
    ]
}

fn delays() -> StageDelays {
    StageDelays::default()
        .endpointing(ms(300))
        .stt_final(ms(40))
        .mid_first_token(ms(250))
        .tts_first_audio(ms(120))
        .output(ms(20))
}

fn turns(heard: &str, final_text: &str) -> Vec<BenchTurn> {
    vec![BenchTurn::new(script(heard, final_text), delays())]
}

fn speculating() -> BenchmarkOptions {
    BenchmarkOptions::default().speculation(SpeculationConfig::default().enabled(true))
}

fn run(
    turns: &[BenchTurn],
    mid: &dyn Mid,
    options: &BenchmarkOptions,
) -> Result<(BenchmarkRun, ManualClock), Error> {
    let clock = ManualClock::new();
    let run = block_on(run_benchmark_with(
        turns,
        mid,
        &ScriptedTts::new(),
        &clock,
        options,
    ))?;
    Ok((run, clock))
}

fn mark(run: &BenchmarkRun, mark: Mark) -> Option<Duration> {
    run.traces[0].mark(mark)
}

fn total(run: &BenchmarkRun) -> Option<Duration> {
    run.traces[0].row(LatencyRow::Total)
}

#[test]
fn options_default_to_no_speculation_and_match_the_plain_benchmark() -> Result<(), Error> {
    assert_eq!(BenchmarkOptions::default().speculation, None);
    let turns = turns(QUESTION, QUESTION);
    let mid = ScriptedMid::new(reply);
    let (with_options, _) = run(&turns, &mid, &BenchmarkOptions::default())?;
    let plain = block_on(run_benchmark(
        &turns,
        &mid,
        &ScriptedTts::new(),
        &ManualClock::new(),
    ))?;
    assert_eq!(with_options, plain);
    assert_eq!(with_options.speculation, None);
    assert_eq!(mark(&with_options, Mark::SpeculationStart), None);
    assert_eq!(total(&with_options), Some(ms(730)));
    Ok(())
}

#[test]
fn a_hit_after_the_silence_minimum_shortens_the_total() -> Result<(), Error> {
    let (run, clock) = run(
        &turns(QUESTION, QUESTION),
        &ScriptedMid::new(reply),
        &speculating(),
    )?;
    let expected = [
        (Mark::SpeechEnd, 0),
        (Mark::SpeculationStart, 200),
        (Mark::MidRequest, 200),
        (Mark::EndpointDecision, 300),
        (Mark::SttFinal, 340),
        (Mark::FirstMidToken, 450),
        (Mark::TtsRequest, 450),
        (Mark::FirstTtsAudio, 570),
        (Mark::FirstSpeakerSample, 590),
    ];
    for (name, at) in expected {
        assert_eq!(mark(&run, name), Some(ms(at)), "{name:?}");
    }
    assert_eq!(total(&run), Some(ms(590)));
    assert_eq!(clock.now(), ms(590));
    assert_eq!(run.agent_text, vec!["You said what time is it.".to_owned()]);
    let stats = run.speculation.ok_or(Error::Backend("no stats".into()))?;
    assert_eq!((stats.started, stats.hits, stats.discards), (1, 1, 0));
    assert_eq!(stats.saved, ms(140));
    Ok(())
}

#[test]
fn an_end_of_turn_hint_speculates_at_the_speech_end() -> Result<(), Error> {
    let mut script = script(QUESTION, QUESTION);
    script.push(SttEvent::EndOfTurnHint { p: 0.9 });
    let turns = vec![BenchTurn::new(script, delays())];
    let (run, _) = run(&turns, &ScriptedMid::new(reply), &speculating())?;
    assert_eq!(mark(&run, Mark::SpeculationStart), Some(ms(0)));
    assert_eq!(mark(&run, Mark::FirstMidToken), Some(ms(250)));
    assert_eq!(mark(&run, Mark::TtsRequest), Some(ms(340)));
    assert_eq!(total(&run), Some(ms(480)));
    Ok(())
}

#[test]
fn a_changed_final_restarts_and_keeps_the_speculation_start() -> Result<(), Error> {
    let (run, _) = run(
        &turns(QUESTION, CHANGED),
        &ScriptedMid::new(reply),
        &speculating(),
    )?;
    assert_eq!(mark(&run, Mark::SpeculationStart), Some(ms(200)));
    assert_eq!(mark(&run, Mark::MidRequest), Some(ms(340)));
    assert_eq!(mark(&run, Mark::FirstMidToken), Some(ms(590)));
    assert_eq!(total(&run), Some(ms(730)));
    assert_eq!(
        run.agent_text,
        vec!["You said what time is it in Paris.".to_owned()]
    );
    let stats = run.speculation.ok_or(Error::Backend("no stats".into()))?;
    assert_eq!((stats.started, stats.hits, stats.discards), (1, 0, 1));
    assert_eq!(stats.wasted_tokens, 3);
    Ok(())
}

#[test]
fn the_silence_minimum_at_the_endpoint_still_speculates_and_past_it_does_not() -> Result<(), Error>
{
    let mid = ScriptedMid::new(reply);
    let at = BenchmarkOptions::default().speculation(
        SpeculationConfig::default()
            .enabled(true)
            .min_silence(ms(300)),
    );
    let (run_at, _) = run(&turns(QUESTION, QUESTION), &mid, &at)?;
    assert_eq!(mark(&run_at, Mark::SpeculationStart), Some(ms(300)));
    assert_eq!(total(&run_at), Some(ms(690)));

    let past = BenchmarkOptions::default().speculation(
        SpeculationConfig::default()
            .enabled(true)
            .min_silence(ms(300) + Duration::from_nanos(1)),
    );
    let (run_past, _) = run(&turns(QUESTION, QUESTION), &mid, &past)?;
    assert_eq!(mark(&run_past, Mark::SpeculationStart), None);
    assert_eq!(total(&run_past), Some(ms(730)));
    let stats = run_past
        .speculation
        .ok_or(Error::Backend("no stats".into()))?;
    assert_eq!(stats.started, 0);
    Ok(())
}

#[test]
fn no_speculation_start_is_marked_when_none_ran() -> Result<(), Error> {
    let disabled = BenchmarkOptions::default().speculation(SpeculationConfig::default());
    let turns = turns(QUESTION, QUESTION);
    let (off, _) = run(&turns, &ScriptedMid::new(reply), &disabled)?;
    assert_eq!(mark(&off, Mark::SpeculationStart), None);
    assert_eq!(total(&off), Some(ms(730)));

    let (echo, _) = run(&turns, &EchoMid::new(), &speculating())?;
    assert_eq!(mark(&echo, Mark::SpeculationStart), None);
    assert_eq!(echo.agent_text, vec![format!("echo: {QUESTION}")]);
    assert_eq!(echo.speculation.map(|stats| stats.started), Some(0));

    let no_stop = vec![BenchTurn::new(
        vec![SttEvent::SpeechStarted, partial(QUESTION)],
        delays(),
    )];
    let (unended, _) = run(&no_stop, &ScriptedMid::new(reply), &speculating())?;
    assert_eq!(unended.traces[0].mark(Mark::SpeechEnd), None);
    assert_eq!(mark(&unended, Mark::SpeculationStart), None);
    Ok(())
}

#[test]
fn the_same_turns_report_with_and_without_speculation() -> Result<(), Error> {
    let turns: Vec<BenchTurn> = (0..10)
        .map(|i| {
            let final_text = if i % 2 == 0 { QUESTION } else { CHANGED };
            BenchTurn::new(script(QUESTION, final_text), delays())
        })
        .collect();
    let mid = ScriptedMid::new(reply);
    let (without, _) = run(&turns, &mid, &BenchmarkOptions::default())?;
    let (with, clock) = run(&turns, &mid, &speculating())?;
    assert_eq!(with.agent_text, without.agent_text);
    for report in [&with.report, &without.report] {
        for row in LatencyRow::ALL {
            let summary = report.row(row).ok_or(Error::Backend("row".into()))?;
            assert_eq!((summary.samples, summary.incomplete), (10, 0), "{row:?}");
        }
    }
    let p = |run: &BenchmarkRun, percent: fn(&voco_core::RowSummary) -> Option<Duration>| {
        run.report.row(LatencyRow::Total).and_then(percent)
    };
    assert_eq!(p(&without, |row| row.p50), Some(ms(730)));
    assert_eq!(p(&without, |row| row.p90), Some(ms(730)));
    assert_eq!(p(&with, |row| row.p50), Some(ms(590)));
    assert_eq!(p(&with, |row| row.p90), Some(ms(730)));
    let starts = with
        .traces
        .iter()
        .filter(|trace| trace.mark(Mark::SpeculationStart).is_some())
        .count();
    assert_eq!(starts, 10);
    assert!(
        without
            .traces
            .iter()
            .all(|trace| trace.mark(Mark::SpeculationStart).is_none())
    );
    let stats = with.speculation.ok_or(Error::Backend("no stats".into()))?;
    assert_eq!((stats.started, stats.hits, stats.discards), (10, 5, 5));
    assert_eq!(clock.now(), ms(5 * 590 + 5 * 730));
    Ok(())
}

#[test]
fn a_speculation_in_a_turn_that_never_ends_is_marked_and_discarded() -> Result<(), Error> {
    let hinted = |tail: SttEvent| {
        vec![BenchTurn::new(
            vec![
                SttEvent::SpeechStarted,
                partial(QUESTION),
                SttEvent::EndOfTurnHint { p: 0.9 },
                tail,
            ],
            delays(),
        )]
    };
    for (turns, speech_end) in [
        (hinted(final_event(QUESTION)), None),
        (hinted(SttEvent::SpeechStopped), Some(ms(0))),
    ] {
        let (run, _) = run(&turns, &ScriptedMid::new(reply), &speculating())?;
        assert_eq!(run.agent_text, vec![String::new()]);
        assert_eq!(mark(&run, Mark::SpeculationStart), Some(ms(0)));
        assert_eq!(mark(&run, Mark::SpeechEnd), speech_end);
        assert_eq!(mark(&run, Mark::MidRequest), None);
        let stats = run.speculation.ok_or(Error::Backend("no stats".into()))?;
        assert_eq!((stats.started, stats.hits, stats.discards), (1, 0, 1));
        assert_eq!(stats.wasted_tokens, 3);
    }
    Ok(())
}
