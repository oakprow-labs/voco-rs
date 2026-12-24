#![allow(clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::time::Duration;

use voco_cli::{BenchOptions, CliError, Command, Middle, parse};

const ECHO: [&str; 3] = ["bench", "--mid", "echo"];
const FLAGS: [&str; 9] = [
    "--mid",
    "--stt-dir",
    "--tts-dir",
    "--llm-url",
    "--llm-model",
    "--system",
    "--repeat",
    "--hardware",
    "--time-limit",
];

fn bench(more: &[&str]) -> Result<BenchOptions, CliError> {
    match parse(ECHO.iter().chain(more))? {
        Command::Bench(options) => Ok(options),
        other => panic!("{other:?}"),
    }
}

/// The message for a command line that is refused, which always gives exit code 2.
fn refused(line: &[&str]) -> String {
    let error = parse(line).expect_err(&format!("{line:?}"));
    assert_eq!(error.exit_code(), 2, "{error}");
    error.to_string()
}

#[test]
fn a_bench_line_with_every_flag_of_the_echo() {
    let options = bench(&[
        "--stt-dir",
        "wenet",
        "--tts-dir",
        "phonon",
        "--repeat",
        "3",
        "--hardware",
        "my desk",
        "--time-limit",
        "90",
    ])
    .unwrap();
    assert_eq!(options.middle, Middle::Echo);
    assert_eq!(options.stt_dir.as_deref(), Some(Path::new("wenet")));
    assert_eq!(options.tts_dir.as_deref(), Some(Path::new("phonon")));
    assert_eq!(options.repeat, 3);
    assert_eq!(options.hardware.as_deref(), Some("my desk"));
    assert_eq!(options.time_limit, Duration::from_secs(90));
}

#[test]
fn what_is_left_out_has_its_default() {
    let options = bench(&[]).unwrap();
    assert_eq!((options.stt_dir, options.tts_dir), (None, None));
    assert_eq!(options.repeat, 1);
    assert_eq!(options.hardware, None);
    assert_eq!(options.time_limit, Duration::from_secs(3600));
}

#[test]
fn a_server_answers_as_in_a_talk() {
    let line = [
        "bench",
        "--llm-url",
        "http://localhost/v1",
        "--llm-model",
        "small",
        "--system",
        "Be brief.",
    ];
    match parse(line).unwrap() {
        Command::Bench(options) => match options.middle {
            Middle::OpenAiCompat {
                url, model, system, ..
            } => {
                assert_eq!((&*url, &*model), ("http://localhost/v1", "small"));
                assert_eq!(system.as_deref(), Some("Be brief."));
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    assert!(refused(&["bench"]).starts_with("nothing answers the user: "));
}

#[test]
fn a_flag_needs_its_value_and_may_be_given_once() {
    for flag in FLAGS {
        assert_eq!(refused(&["bench", flag]), format!("{flag} needs a value"));
        assert_eq!(
            refused(&["bench", flag, "1", flag, "2"]),
            format!("{flag} was given twice")
        );
    }
}

#[test]
fn a_flag_of_the_other_command_is_unknown() {
    for flag in ["--in", "--out"] {
        assert_eq!(
            refused(&["bench", flag, "x"]),
            format!("unknown flag {flag}")
        );
    }
    for flag in ["--repeat", "--hardware"] {
        assert_eq!(
            refused(&["talk", flag, "1"]),
            format!("unknown flag {flag}")
        );
    }
}

#[test]
fn the_clips_are_played_1_to_10_times() {
    for (value, repeat) in [("1", 1), ("2", 2), ("9", 9), ("10", 10)] {
        assert_eq!(bench(&["--repeat", value]).unwrap().repeat, repeat);
    }
    for value in ["0", "11", "-1", "1.5", "two", "", "99999999999999999999"] {
        assert_eq!(
            refused(&[&ECHO[..], &["--repeat", value]].concat()),
            format!("--repeat takes 1 to 10, not {value:?}")
        );
    }
}

#[test]
fn the_time_limit_is_1_to_3600_whole_seconds() {
    for (value, seconds) in [("1", 1), ("3600", 3600)] {
        let options = bench(&["--time-limit", value]).unwrap();
        assert_eq!(options.time_limit, Duration::from_secs(seconds));
    }
    for value in ["0", "3601"] {
        assert_eq!(
            refused(&[&ECHO[..], &["--time-limit", value]].concat()),
            format!("--time-limit takes 1 to 3600 whole seconds, not {value:?}")
        );
    }
}

#[test]
fn the_hardware_needs_a_name() {
    for blank in ["", " ", "\t\n"] {
        assert_eq!(
            refused(&[&ECHO[..], &["--hardware", blank]].concat()),
            "--hardware takes the name of a machine"
        );
    }
    assert_eq!(
        bench(&["--hardware", " x "]).unwrap().hardware.as_deref(),
        Some(" x ")
    );
}

#[test]
fn the_help_of_bench_is_the_help() {
    assert_eq!(parse(["bench", "--help"]).unwrap(), Command::Help);
}
