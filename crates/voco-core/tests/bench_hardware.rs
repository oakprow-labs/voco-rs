use std::time::Duration;

use futures::executor::block_on;
use voco_core::{
    BenchTurn, BenchmarkOptions, BenchmarkRun, Clock, EchoMid, Error, ManualClock, Mid,
    ScriptedMid, ScriptedTts, SpeculationConfig, StageDelays, SttEvent, run_benchmark,
    run_benchmark_with,
};

const QUESTION: &str = "what time is it";
const CHANGED: &str = "what time is it in Paris";
const LABEL: &str = "M2 MacBook Air, 16 GB";

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn reply(text: &str) -> Vec<String> {
    vec!["You said ".into(), text.into(), ".".into()]
}

fn script(final_text: &str) -> Vec<SttEvent> {
    vec![
        SttEvent::SpeechStarted,
        SttEvent::Partial {
            text: QUESTION.into(),
            stable_prefix_len: QUESTION.len(),
        },
        SttEvent::Final {
            text: final_text.into(),
            start_ms: 0,
            end_ms: 800,
        },
        SttEvent::SpeechStopped,
    ]
}

fn turns() -> Vec<BenchTurn> {
    (0..6)
        .map(|i| {
            let final_text = if i % 2 == 0 { QUESTION } else { CHANGED };
            let delays = StageDelays::default()
                .endpointing(ms(300))
                .stt_final(ms(40))
                .mid_first_token(ms(100 + 50 * i))
                .tts_first_audio(ms(120))
                .output(ms(20));
            BenchTurn::new(script(final_text), delays)
        })
        .collect()
}

fn speculating() -> BenchmarkOptions {
    BenchmarkOptions::default().speculation(SpeculationConfig::default().enabled(true))
}

fn run(
    turns: &[BenchTurn],
    mid: &dyn Mid,
    options: &BenchmarkOptions,
) -> Result<(BenchmarkRun, Duration), Error> {
    let clock = ManualClock::new();
    let run = block_on(run_benchmark_with(
        turns,
        mid,
        &ScriptedTts::new(),
        &clock,
        options,
    ))?;
    Ok((run, clock.now()))
}

#[test]
fn the_hardware_label_defaults_to_none_on_the_options_and_the_run() -> Result<(), Error> {
    assert_eq!(BenchmarkOptions::default().hardware, None);
    let plain = block_on(run_benchmark(
        &turns(),
        &EchoMid::new(),
        &ScriptedTts::new(),
        &ManualClock::new(),
    ))?;
    assert_eq!(plain.hardware, None);
    let (with_default, _) = run(&turns(), &EchoMid::new(), &BenchmarkOptions::default())?;
    assert_eq!(with_default.hardware, None);
    Ok(())
}

#[test]
fn the_setter_stores_the_label_as_given() {
    let options = BenchmarkOptions::default().hardware(LABEL);
    assert_eq!(options.hardware.as_deref(), Some(LABEL));
    let owned = BenchmarkOptions::default().hardware(String::from(LABEL));
    assert_eq!(owned, options);
    let replaced = options.hardware("other");
    assert_eq!(replaced.hardware.as_deref(), Some("other"));
}

#[test]
fn the_label_reaches_the_run_unchanged_including_empty_and_non_ascii_text() -> Result<(), Error> {
    for label in [
        LABEL,
        "",
        "  padded  ",
        "Raspberry Pi 5 \u{2013} 8 GB, \u{65e5}\u{672c}",
    ] {
        let options = BenchmarkOptions::default().hardware(label);
        let (labelled, _) = run(&turns(), &ScriptedMid::new(reply), &options)?;
        assert_eq!(labelled.hardware.as_deref(), Some(label), "{label:?}");
    }
    Ok(())
}

#[test]
fn speculation_on_and_off_both_keep_the_label() -> Result<(), Error> {
    let mid = ScriptedMid::new(reply);
    for options in [
        BenchmarkOptions::default().hardware(LABEL),
        speculating().hardware(LABEL),
        BenchmarkOptions::default()
            .hardware(LABEL)
            .speculation(SpeculationConfig::default()),
    ] {
        let (labelled, _) = run(&turns(), &mid, &options)?;
        assert_eq!(labelled.hardware.as_deref(), Some(LABEL));
    }
    let (spec, _) = run(&turns(), &mid, &speculating().hardware(LABEL))?;
    let stats = spec.speculation.ok_or(Error::Backend("no stats".into()))?;
    assert!(stats.started > 0);
    Ok(())
}

#[test]
fn a_run_with_no_turns_keeps_the_label() -> Result<(), Error> {
    for options in [
        BenchmarkOptions::default().hardware(LABEL),
        speculating().hardware(LABEL),
    ] {
        let (empty, _) = run(&[], &EchoMid::new(), &options)?;
        assert!(empty.traces.is_empty());
        assert_eq!(empty.hardware.as_deref(), Some(LABEL));
    }
    Ok(())
}

#[test]
fn the_label_changes_no_timing_count_or_text() -> Result<(), Error> {
    let mid = ScriptedMid::new(reply);
    for options in [BenchmarkOptions::default(), speculating()] {
        let (plain, plain_end) = run(&turns(), &mid, &options)?;
        let (mut labelled, labelled_end) = run(&turns(), &mid, &options.clone().hardware(LABEL))?;
        assert_eq!(labelled_end, plain_end);
        assert_eq!(labelled.traces, plain.traces);
        assert_eq!(labelled.report, plain.report);
        assert_eq!(labelled.report.to_string(), plain.report.to_string());
        assert_eq!(labelled.agent_text, plain.agent_text);
        assert_eq!(labelled.speculation, plain.speculation);
        labelled.hardware = None;
        assert_eq!(labelled, plain);
    }
    Ok(())
}
