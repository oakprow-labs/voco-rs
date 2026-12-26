#![allow(clippy::unwrap_used)]

mod support;

use std::ffi::OsString;

use support::{MS, binary, folder, recording_at, voco, write_speech};

const NOTICE: &str = include_str!("../../../NOTICE");

#[tokio::test(start_paused = true)]
async fn the_echo_tells_how_long_you_spoke_and_answers_with_a_tone() {
    let folder = folder("echo");
    let (question, reply) = (folder.join("q.wav"), folder.join("reply.wav"));
    write_speech(&question);
    let line = [
        "talk",
        "--mid",
        "echo",
        "--in",
        question.to_str().unwrap(),
        "--out",
        reply.to_str().unwrap(),
    ];
    let (code, out, err) = voco(&line, &[]).await;
    assert_eq!(code, 0, "{err}");
    let mut lines = out.lines();
    let heard = lines.next().unwrap().strip_prefix("you: ").unwrap();
    assert_eq!(lines.next().unwrap(), format!("agent: echo: {heard}"));
    assert_eq!(lines.next(), None);
    let seconds: f64 = heard
        .strip_suffix(" seconds of audio")
        .unwrap()
        .parse()
        .unwrap();
    // A second of speech, 300 ms from before it and the 600 ms that end the turn. The detector
    // finds the start up to 100 ms and the end up to 200 ms off.
    assert!((1.8..=2.2).contains(&seconds), "{heard}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("stand-ins"), "{err}");

    let samples = recording_at(&reply);
    let first = samples.iter().position(|s| s.abs() > 0.1).unwrap();
    let loud = samples.iter().filter(|s| s.abs() > 0.1).count();
    assert!(first > 1900 * MS, "the reply comes after the speech");
    assert!(loud > 500 * MS, "{} ms of tone", loud / MS);
}

#[tokio::test]
async fn the_help_names_every_flag_and_goes_to_the_output() {
    let (code, out, err) = voco(&["--help"], &[]).await;
    assert_eq!((code, err.as_str()), (0, ""));
    for word in [
        "voco talk",
        "voco credits",
        "--in",
        "--out",
        "--mid echo",
        "--stt-dir",
        "--tts-dir",
        "--llm-url",
        "--llm-model",
        "--system",
        "--time-limit",
        "VOCO_STT_WENET_DIR",
        "VOCO_PHONON_DIR",
        "VOCO_LLM_API_KEY",
    ] {
        assert!(out.contains(word), "{word}");
    }
}

#[tokio::test]
async fn a_bad_command_line_gives_2_and_a_failed_run_1() {
    let (code, out, err) = voco(&["talk", "--loud"], &[]).await;
    assert_eq!((code, out.as_str()), (2, ""));
    assert_eq!(
        err,
        "voco: unknown flag --loud\nRun 'voco --help' for the flags.\n"
    );

    let (code, out, err) = voco(&["talk", "--mid", "echo", "--in", "no-such.wav"], &[]).await;
    assert_eq!((code, out.as_str()), (1, ""));
    let last = err.lines().last().unwrap();
    assert!(last.starts_with("voco: cannot read no-such.wav: "), "{err}");
}

#[tokio::test]
async fn an_output_that_is_closed_is_a_failed_run_not_a_panic() {
    let mut err = Vec::new();
    let code = voco_cli::run(["credits"], |_| None, &mut support::Closed, &mut err).await;
    assert_eq!(code, 1);
    let code = voco_cli::run(["talk"], |_| None, &mut Vec::new(), &mut support::Closed).await;
    assert_eq!(code, 2);
}

#[test]
fn the_built_program_prints_the_credits() {
    let run = binary(&["credits".into()], &[]);
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8(run.stdout).unwrap(), NOTICE);
    assert!(NOTICE.contains("Apache License, Version 2.0"));
    assert!(NOTICE.contains("covers the code only"));
}

#[test]
fn the_built_program_refuses_a_bad_command_line_with_2() {
    for line in [&[][..], &["talk".into()], &["talk".into(), "-x".into()]] {
        let run = binary(line, &[]);
        assert_eq!(run.status.code(), Some(2));
        assert!(run.stdout.is_empty());
        assert!(run.stderr.starts_with(b"voco: "));
    }
}

/// On the real clock, so it takes as long as the talk, 5 s.
#[test]
fn the_built_program_holds_a_talk() {
    let folder = folder("real-clock");
    let (question, reply) = (folder.join("q.wav"), folder.join("reply.wav"));
    write_speech(&question);
    let mut line = ["talk", "--mid", "echo", "--time-limit", "60", "--in"]
        .map(OsString::from)
        .to_vec();
    line.extend([question.into(), "--out".into(), reply.clone().into()]);
    let run = binary(&line, &[]);
    let out = String::from_utf8(run.stdout).unwrap();
    let err = String::from_utf8(run.stderr).unwrap();
    assert_eq!(run.status.code(), Some(0), "{err}");
    assert!(out.starts_with("you: "), "{out}");
    assert!(out.contains("\nagent: echo: "), "{out}");
    assert!(recording_at(&reply).iter().any(|s| s.abs() > 0.1));
}
