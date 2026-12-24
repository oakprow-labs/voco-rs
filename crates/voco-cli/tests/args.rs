#![allow(clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use voco_cli::{CliError, Command, Middle, TalkOptions, parse};

fn talk(line: &[&str]) -> Result<TalkOptions, CliError> {
    match parse(["talk"].iter().chain(line))? {
        Command::Talk(options) => Ok(options),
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
fn a_talk_line_with_every_flag_of_the_echo() {
    let options = talk(&[
        "--in",
        "q1.wav",
        "--out",
        "reply.wav",
        "--in",
        "q2.flac",
        "--mid",
        "echo",
        "--stt-dir",
        "wenet",
        "--tts-dir",
        "phonon",
        "--time-limit",
        "90",
    ])
    .unwrap();
    assert_eq!(
        options.inputs,
        [PathBuf::from("q1.wav"), PathBuf::from("q2.flac")]
    );
    assert_eq!(options.output.as_deref(), Some(Path::new("reply.wav")));
    assert_eq!(options.middle, Middle::Echo);
    assert_eq!(options.stt_dir.as_deref(), Some(Path::new("wenet")));
    assert_eq!(options.tts_dir.as_deref(), Some(Path::new("phonon")));
    assert_eq!(options.time_limit, Duration::from_secs(90));
}

#[test]
fn what_is_left_out_has_its_default() {
    let options = talk(&["--in", "q.wav", "--mid", "echo"]).unwrap();
    assert_eq!(options.output, None);
    assert_eq!(options.stt_dir, None);
    assert_eq!(options.tts_dir, None);
    assert_eq!(options.time_limit, Duration::from_secs(600));
}

#[test]
fn a_language_model_has_an_address_a_name_and_instructions() {
    let line = [
        "--in",
        "q.wav",
        "--llm-url",
        "http://localhost:8080/v1",
        "--llm-model",
        "small",
    ];
    for (more, expected) in [
        (vec![], None),
        (vec!["--system", "Be brief."], Some("Be brief.")),
    ] {
        match talk(&[&line[..], &more].concat()).unwrap().middle {
            Middle::OpenAiCompat {
                url, model, system, ..
            } => {
                assert_eq!(url, "http://localhost:8080/v1");
                assert_eq!(model, "small");
                assert_eq!(system.as_deref(), expected);
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_flag_without_its_value_is_refused() {
    for flag in [
        "--in",
        "--out",
        "--mid",
        "--stt-dir",
        "--tts-dir",
        "--llm-url",
        "--llm-model",
        "--system",
        "--time-limit",
    ] {
        let expected = format!("{flag} needs a value");
        assert_eq!(refused(&["talk", flag]), expected);
        assert_eq!(refused(&["talk", flag, "--mid", "echo"]), expected);
    }
}

#[test]
fn only_in_may_be_given_twice() {
    for flag in [
        "--out",
        "--mid",
        "--stt-dir",
        "--tts-dir",
        "--llm-url",
        "--llm-model",
        "--system",
        "--time-limit",
    ] {
        let message = refused(&["talk", "--in", "q.wav", flag, "1", flag, "2"]);
        assert_eq!(message, format!("{flag} was given twice"));
    }
}

#[test]
fn an_unknown_command_or_flag_is_refused_by_name() {
    assert_eq!(refused(&["sing"]), "unknown command sing");
    assert_eq!(refused(&["--in", "q.wav"]), "unknown command --in");
    for flag in ["--loud", "-o", "q.wav", ""] {
        assert_eq!(
            refused(&["talk", flag, "x"]),
            format!("unknown flag {flag}")
        );
    }
    assert_eq!(
        refused(&["talk", "--in=q.wav", "x"]),
        "unknown flag --in=[hidden]"
    );
    assert_eq!(refused(&["credits", "x"]), "credits takes no more: x");
    assert!(refused(&[]).contains("no command"));
}

#[test]
fn the_time_limit_is_1_to_3600_whole_seconds() {
    let line = ["--in", "q.wav", "--mid", "echo", "--time-limit"];
    for (value, seconds) in [("1", 1), ("2", 2), ("3599", 3599), ("3600", 3600)] {
        let options = talk(&[&line[..], &[value]].concat()).unwrap();
        assert_eq!(options.time_limit, Duration::from_secs(seconds));
    }
    for value in ["0", "3601", "-1", "1.5", "1s", "", "99999999999999999999"] {
        let message = refused(&[&["talk"], &line[..], &[value]].concat());
        assert_eq!(
            message,
            format!("--time-limit takes 1 to 3600 whole seconds, not {value:?}")
        );
    }
}

#[test]
fn a_middle_has_to_be_chosen() {
    let message = refused(&["talk", "--in", "q.wav"]);
    assert!(message.contains("--llm-url"), "{message}");
    assert!(message.contains("--mid echo"), "{message}");
}

#[test]
fn an_address_starts_with_http_or_https() {
    let line = ["--in", "q.wav", "--llm-model", "small", "--llm-url"];
    for url in ["http://localhost", "https://example.com/v1", "HTTPS://x"] {
        let middle = talk(&[&line[..], &[url]].concat()).unwrap().middle;
        assert!(matches!(middle, Middle::OpenAiCompat { url: kept, .. } if kept == url));
    }
    // Not repeated, because an address may hold a password.
    for url in ["localhost:8080/v1", "http:/x", "ftp://x", " http://x", ""] {
        assert_eq!(
            refused(&[&["talk"], &line[..], &[url]].concat()),
            "--llm-url takes an address that starts with http:// or https://"
        );
    }
}

#[test]
fn the_options_are_shown_without_what_may_be_secret_in_the_address() {
    for (url, shown) in [
        ("http://localhost:8080/v1", "http://localhost:8080/v1"),
        ("http://me:secret@localhost", "http://[hidden]@localhost"),
        ("http://a/v1?key=secret", "http://a/v1?[hidden]"),
        ("http://me:secret@x@a", "http://[hidden]@a"),
        ("http://a/v1?key=secret?x", "http://a/v1?[hidden]"),
        ("http://me:secret?x@a", "http://[hidden]"),
    ] {
        let line = ["--in", "q.wav", "--llm-model", "small", "--llm-url", url];
        let debug = format!("{:?}", talk(&line).unwrap());
        let middle =
            format!("middle: OpenAiCompat {{ url: {shown:?}, model: \"small\", system: None }}, ");
        assert!(debug.contains(&middle), "{debug}");
    }
    assert_eq!(format!("{:?}", Middle::Echo), "Echo");
}

/// A key belongs into a variable, but may be given as a flag by mistake.
#[test]
fn a_refusal_does_not_repeat_what_may_be_secret() {
    for (url, shown) in [
        (
            "http://me:secret@localhost/v1",
            "http://[hidden]@localhost/v1",
        ),
        ("http://localhost/v1?secret", "http://localhost/v1?[hidden]"),
        (
            "http://me:secret@localhost/v1?key=secret",
            "http://[hidden]@localhost/v1?[hidden]",
        ),
    ] {
        let with_url = &format!("--llm-url={url}");
        for (line, message) in [
            (vec!["talk", url], format!("unknown flag {shown}")),
            (
                vec!["talk", with_url],
                "unknown flag --llm-url=[hidden]".into(),
            ),
            (vec![url], format!("unknown command {shown}")),
            (vec![with_url], "unknown command --llm-url=[hidden]".into()),
            (
                vec!["credits", url],
                format!("credits takes no more: {shown}"),
            ),
            (
                vec!["talk", "--mid", url],
                format!("--mid takes echo, not {shown:?}"),
            ),
            (
                vec!["talk", "--time-limit", url],
                format!("--time-limit takes 1 to 3600 whole seconds, not {shown:?}"),
            ),
        ] {
            assert_eq!(refused(&line), message);
        }
    }
}

/// `voco talk NAME=value` is an easy slip: a shell takes a variable only before the command.
#[test]
fn a_refusal_hides_every_value_after_an_equals_sign() {
    for (arg, shown) in [
        ("VOCO_LLM_API_KEY=secret", "VOCO_LLM_API_KEY=[hidden]"),
        ("\u{2014}llm-api-key=secret", "\u{2014}llm-api-key=[hidden]"),
        ("--llm-api-key=secret", "--llm-api-key=[hidden]"),
        ("--llm-model=secret", "--llm-model=[hidden]"),
        ("-k=secret", "-k=[hidden]"),
        ("k=secret=secret", "k=[hidden]"),
        ("k=secret?secret", "k=[hidden]"),
        ("k=", "k=[hidden]"),
        ("=secret", "=[hidden]"),
        (
            "http://me:secret@a/k=secret",
            "http://[hidden]@a/k=[hidden]",
        ),
        ("--k=secret@secret", "--k=[hidden]"),
        // Without a hyphen, this may be an address with the `=` in its password.
        ("k=secret@secret", "[hidden]"),
        ("http://me:secret=secret@a", "[hidden]"),
        ("secret==@a", "[hidden]"),
        // This may be one too, after a flag without its space.
        ("--llm-urlhttp://me:secret=secret@a", "[hidden]"),
        ("--llm-urlme:secret=secret@a", "[hidden]"),
        ("-http://me:secret=secret@a", "[hidden]"),
        (
            "--llm-urlhttp://me:secret@a/k=secret",
            "[hidden]@a/k=[hidden]",
        ),
    ] {
        let flag = format!("unknown flag {shown}");
        assert_eq!(refused(&["talk", arg]), flag);
        assert_eq!(refused(&["bench", arg]), flag);
        assert_eq!(refused(&[arg]), format!("unknown command {shown}"));
        let extra = format!("credits takes no more: {shown}");
        assert_eq!(refused(&["credits", arg]), extra);
    }
    let arg = "VOCO_LLM_API_KEY=secret";
    assert_eq!(
        refused(&["talk", "--mid", arg]),
        "--mid takes echo, not \"VOCO_LLM_API_KEY=[hidden]\""
    );
    assert_eq!(
        refused(&["talk", "--time-limit", arg]),
        "--time-limit takes 1 to 3600 whole seconds, not \"VOCO_LLM_API_KEY=[hidden]\""
    );
}

#[test]
fn flags_that_contradict_each_other_are_refused() {
    let url = ["talk", "--in", "q.wav", "--llm-url", "http://localhost"];
    assert_eq!(refused(&url), "--llm-url needs --llm-model");
    assert_eq!(
        refused(&[&url[..], &["--mid", "echo"]].concat()),
        "--mid echo and --llm-url exclude each other"
    );
    for flag in ["--llm-model", "--system"] {
        let echo = ["talk", "--in", "q.wav", "--mid", "echo", flag, "x"];
        assert_eq!(refused(&echo), format!("{flag} needs --llm-url"));
    }
    assert_eq!(
        refused(&["talk", "--in", "q.wav", "--mid", "parrot"]),
        "--mid takes echo, not \"parrot\""
    );
}

#[test]
fn a_talk_without_files_says_that_there_is_no_microphone_yet() {
    let message = refused(&["talk", "--mid", "echo"]);
    assert!(message.contains("--in"), "{message}");
    assert!(message.contains("microphone"), "{message}");
}

#[test]
fn the_short_commands() {
    assert_eq!(parse(["credits"]).unwrap(), Command::Credits);
    for help in [
        &["help"][..],
        &["--help"],
        &["-h"],
        &["talk", "--in", "--help"],
        &["credits", "-h"],
    ] {
        assert_eq!(parse(help).unwrap(), Command::Help, "{help:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_name_need_not_be_text_but_an_address_must() {
    use std::os::unix::ffi::OsStringExt;

    let odd = || OsString::from_vec(vec![b'q', 0xff]);
    let line = |flag: &str, value| {
        let mut line = ["talk", "--mid", "echo", "--in", "q.wav"]
            .map(OsString::from)
            .to_vec();
        line.extend([flag.into(), value]);
        parse(line)
    };
    match line("--in", odd()).unwrap() {
        Command::Talk(options) => assert_eq!(options.inputs[1], PathBuf::from(odd())),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        line("--llm-url", odd()).unwrap_err().to_string(),
        "--llm-url takes text in UTF-8"
    );
}
