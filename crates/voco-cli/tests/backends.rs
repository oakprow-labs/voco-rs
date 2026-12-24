//! What the program builds its stages from: model directories, a language model server and the
//! variables. The tests with a server run on the real clock, because the paused one jumps ahead
//! while the program waits for the network.
#![allow(clippy::unwrap_used)]

mod support;

use std::ffi::OsString;
use std::path::Path;

use support::*;
use voco_test_sse::{FakeServer, Script, Step};

const KEY: &str = "sk-voco-0123456789";
const PHONON_FILES: [&str; 4] = [
    "model.q8.gguf",
    "config.json",
    "tokenizer.json",
    "default-voice.safetensors",
];

fn line<'a>(more: &[&'a str]) -> Vec<&'a str> {
    [&["talk", "--in", "q.wav", "--mid", "echo"], more].concat()
}

/// The line that asks the server at `url` about `files`.
fn ask<'a>(url: &'a str, files: &'a [String]) -> Vec<&'a str> {
    let mut line = vec!["talk", "--llm-url", url, "--llm-model", "small"];
    for file in files {
        line.extend(["--in", file]);
    }
    line
}

/// Writes this many questions, and returns their paths.
fn questions(folder: &Path, count: usize) -> Vec<String> {
    let paths = (1..=count).map(|n| folder.join(format!("q{n}.wav")));
    paths
        .map(|path| {
            write_speech(&path);
            path.into_os_string().into_string().unwrap()
        })
        .collect()
}

#[tokio::test]
async fn a_missing_model_directory_names_the_missing_files() {
    let missing = folder("no-models").join("missing");
    let dir = missing.to_str().unwrap();
    let speech_to_text = ("speech-to-text", &["tokens.txt"][..]);
    let text_to_speech = ("text-to-speech", &PHONON_FILES[..]);
    for (flags, variables, (stage, files)) in [
        (&["--stt-dir", dir][..], &[][..], speech_to_text),
        (&["--tts-dir", dir], &[], text_to_speech),
        (&[], &[("VOCO_STT_WENET_DIR", dir)], speech_to_text),
        (&[], &[("VOCO_PHONON_DIR", dir)], text_to_speech),
    ] {
        let (code, out, err) = voco(&line(flags), variables).await;
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        let last = err.lines().last().unwrap();
        assert!(
            last.starts_with(&format!("voco: {stage} cannot start: ")),
            "{err}"
        );
        for file in files {
            assert!(last.contains(missing.join(file).to_str().unwrap()), "{err}");
        }
    }
}

#[tokio::test]
async fn a_flag_wins_over_its_variable() {
    let variables = [
        ("VOCO_STT_WENET_DIR", "other"),
        ("VOCO_PHONON_DIR", "other"),
    ];
    for flag in ["--stt-dir", "--tts-dir"] {
        // The other stage must not fail first.
        let variables = variables.map(|(name, dir)| {
            let speaks = name == "VOCO_PHONON_DIR";
            (
                name,
                if speaks == (flag == "--tts-dir") {
                    dir
                } else {
                    ""
                },
            )
        });
        let (code, _, err) = voco(&line(&[flag, "no-such-dir"]), &variables).await;
        assert_eq!(code, 1);
        assert!(err.contains("no-such-dir"), "{err}");
        assert!(!err.contains("other"), "{err}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_variable_counts_as_not_set() {
    let folder = folder("empty-variables");
    let files = questions(&folder, 1);
    let variables = [
        ("VOCO_STT_WENET_DIR", ""),
        ("VOCO_PHONON_DIR", ""),
        ("VOCO_LLM_API_KEY", ""),
    ];
    let (code, _, err) = voco(&["talk", "--mid", "echo", "--in", &files[0]], &variables).await;
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("the speech models are stand-ins"), "{err}");
}

#[tokio::test]
async fn the_only_stand_in_is_named() {
    for (flag, stand_in) in [
        (
            "--stt-dir",
            "text-to-speech is a stand-in without --tts-dir",
        ),
        (
            "--tts-dir",
            "speech-to-text is a stand-in without --stt-dir",
        ),
    ] {
        let (_, _, err) = voco(&line(&[flag, "no-such-dir"]), &[]).await;
        let notes = err.lines().filter(|line| line.contains("stand-in"));
        let notes: Vec<_> = notes.collect();
        assert_eq!(notes.len(), 1, "{err}");
        assert!(notes[0].contains(stand_in), "{err}");
    }
    let both = line(&["--stt-dir", "no-such-dir", "--tts-dir", "no-such-dir"]);
    let (_, _, err) = voco(&both, &[]).await;
    assert!(!err.contains("stand-in"), "{err}");
}

#[tokio::test]
async fn text_to_speech_that_would_use_every_core_is_warned_about() {
    let warned = async |flag, threads: Option<&str>| {
        let threads = threads.map(|threads| ("RAYON_NUM_THREADS", threads));
        let line = line(&[flag, "no-such-dir"]);
        let (_, _, err) = voco(&line, threads.as_slice()).await;
        err.contains("RAYON_NUM_THREADS")
    };
    // What rayon takes for a number of threads. It uses every core for anything else.
    for threads in ["1", "2", "64"] {
        assert!(!warned("--tts-dir", Some(threads)).await, "{threads}");
    }
    for threads in [None, Some(""), Some("0"), Some("-1"), Some("two")] {
        assert!(warned("--tts-dir", threads).await, "{threads:?}");
    }
    assert!(!warned("--stt-dir", None).await);
}

#[tokio::test]
async fn a_slow_build_is_warned_about_where_it_matters() {
    for (flag, needs_avx2) in [("--stt-dir", false), ("--tts-dir", true)] {
        let (_, _, err) = voco(&line(&[flag, "no-such-dir"]), &[]).await;
        assert_eq!(err.contains("debug build"), cfg!(debug_assertions), "{err}");
        let slow = needs_avx2 && voco_tts_phonon::BUILT_WITHOUT_AVX2;
        assert_eq!(err.contains("target-cpu=x86-64-v3"), slow, "{err}");
    }
}

/// The built program, so that its own runtime does the networking. It takes as long as the talk,
/// 10 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_language_model_answers_two_turns_and_is_told_the_first() {
    let folder = folder("two-turns");
    let files = questions(&folder, 2);
    let recording = folder.join("reply.wav");
    let scripts = vec![reply(&["Hel", "lo ", "there."]), reply(&["Good", "bye."])];
    let server = FakeServer::start_each(scripts).await.unwrap();
    let url = format!("{}/v1", server.url());
    let mut line = ask(&url, &files);
    line.extend(["--system", "Be \"brief\".", "--out"]);
    line.push(recording.to_str().unwrap());
    let line: Vec<_> = line.into_iter().map(OsString::from).collect();

    let run = binary(&line, &[("VOCO_LLM_API_KEY", KEY)]);
    let out = String::from_utf8(run.stdout).unwrap();
    let err = String::from_utf8(run.stderr).unwrap();
    assert_eq!(run.status.code(), Some(0), "{err}");
    let lines: Vec<_> = out.lines().collect();
    let [first, answer, second, goodbye] = lines[..] else {
        panic!("{out}");
    };
    assert_eq!(
        [answer, goodbye],
        ["agent: Hello there.", "agent: Goodbye."]
    );
    assert!(!out.contains(KEY) && !err.contains(KEY));

    let [first, second] = [first, second].map(|line| line.strip_prefix("you: ").unwrap());
    let system = r#"{"role":"system","content":"Be \"brief\"."}"#;
    let turn = |role, text| format!(r#"{{"content":"{text}","role":"{role}"}}"#);
    let asked = server.request_nth(0).await.unwrap();
    assert_eq!(asked.path, "/v1/chat/completions");
    let bearer = format!("Bearer {KEY}");
    assert_eq!(asked.header("authorization"), Some(bearer.as_str()));
    let model = r#""model":"small""#;
    assert!(asked.body.contains(model), "{}", asked.body);
    assert!(asked.body.contains(&turn("user", first)), "{}", asked.body);
    let asked = server.request_nth(1).await.unwrap();
    assert_eq!(asked.header("authorization"), Some(bearer.as_str()));
    assert!(asked.body.contains(model), "{}", asked.body);
    let messages = format!(
        r#""messages":[{system},{{"role":"user","content":"{first}"}},{{"role":"assistant","content":"Hello there."}},{{"role":"user","content":"{second}"}}]}}"#
    );
    assert!(asked.body.ends_with(&messages), "{}", asked.body);
    assert!(recording_at(&recording).iter().any(|s| s.abs() > 0.1));
}

#[tokio::test]
async fn a_server_that_repeats_the_key_in_an_error_does_not_get_it_shown() {
    let folder = folder("refused");
    let files = questions(&folder, 2);
    let refusal = format!(r#"{{"error":{{"message":"no access for {KEY}, not even {KEY}"}}}}"#);
    let streamed = Step::send(&format!("data: {refusal}\n\n"));
    let scripts = vec![Script::status(401, &refusal), Script::sse(vec![streamed])];
    let server = FakeServer::start_each(scripts).await.unwrap();
    let url = server.url();
    // As from a file. A server does not repeat the space around it.
    let key = format!(" {KEY} \r\n");
    let (code, out, err) = voco(&ask(&url, &files), &[("VOCO_LLM_API_KEY", &key)]).await;
    assert_eq!(code, 1);
    let sent = server.request().await.unwrap();
    assert_eq!(
        sent.header("authorization"),
        Some(&*format!("Bearer {KEY}"))
    );
    assert!(!out.contains(KEY), "{out}");
    assert!(!err.contains(KEY), "{err}");
    let hidden = "no access for [VOCO_LLM_API_KEY], not even [VOCO_LLM_API_KEY]";
    assert_eq!(err.matches(hidden).count(), 2, "{err}");
    assert!(err.contains("the turn failed in the middle: backend error: HTTP 401: "));
}

/// `voco` cannot tell a reply that reached its length limit from a whole one.
#[tokio::test]
async fn a_filtered_reply_fails_the_turn_but_not_one_that_reached_its_length_limit() {
    let files = questions(&folder("finish-reasons"), 1);
    let failure = "voco: the turn failed in the middle: backend error: the server's content filter \
                   stopped the reply (finish_reason content_filter)";
    for (reason, failures) in [("length", 0), ("content_filter", 1)] {
        let mut script = reply(&["You should never"]);
        let last = format!(r#"{{"choices":[{{"delta":{{}},"finish_reason":"{reason}"}}]}}"#);
        script
            .steps
            .insert(1, Step::send(&format!("data: {last}\n\n")));
        let server = FakeServer::start(script).await.unwrap();
        let (code, _, err) = voco(&ask(&server.url(), &files), &[]).await;
        assert_eq!(err.matches(failure).count(), failures, "{reason}: {err}");
        assert_eq!(usize::from(code), failures, "{reason}: {err}");
    }
}

#[tokio::test]
async fn without_a_key_the_server_gets_none() {
    let files = questions(&folder("no-key"), 1);
    let server = FakeServer::start(reply(&["Hello."])).await.unwrap();
    let url = server.url();
    let (code, _, err) = voco(&ask(&url, &files), &[("VOCO_LLM_API_KEY", "")]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        server.request().await.unwrap().header("authorization"),
        None
    );
}

#[tokio::test]
async fn a_key_that_no_request_can_carry_is_refused_before_the_talk() {
    let files = ["no-such.wav".to_owned()];
    let line = ask("http://localhost:1", &files);
    for key in [
        "sk-\nvoco",
        "sk-\r\nvoco\n",
        "sk-\0voco",
        "sk-\u{1f}voco",
        "sk-\u{7f}voco",
        "sk-\u{80}voco",
        "sk-voc\u{e9}",
        "sk-voco\u{200b}",
        "\u{201c}sk-voco\u{201d}",
    ] {
        let (code, out, err) = voco(&line, &[("VOCO_LLM_API_KEY", key)]).await;
        assert_eq!((code, out.as_str()), (2, ""), "{key:?}: {err}");
        assert!(
            err.starts_with("voco: VOCO_LLM_API_KEY has a character in it that is not printable"),
            "{err}"
        );
        assert!(!err.contains("sk-"), "{err}");
    }
    // The first and the last character that a request can carry. The recording is what is missing.
    let (code, _, err) = voco(&line, &[("VOCO_LLM_API_KEY", "sk- ~voco")]).await;
    assert_eq!(code, 1);
    assert!(err.contains("no-such.wav"), "{err}");
    // Nothing reads the key for the echo.
    let echo = ["talk", "--mid", "echo", "--in", "no-such.wav"];
    let (code, _, _) = voco(&echo, &[("VOCO_LLM_API_KEY", "sk-\nvoco")]).await;
    assert_eq!(code, 1);
}

#[tokio::test]
async fn an_address_that_is_not_valid_is_refused_before_the_talk() {
    let files = ["no-such.wav".to_owned()];
    for url in [
        "http://",
        "http://[::1",
        "http://a b/",
        "https://me:secret@:8080/v1",
        "http://me:secret@localhost:65536/v1",
        "http://me:secret@localhost/v1",
        "http://localhost/v1?key=secret",
        "http://localhost/v1#x",
        "http://[]/v1",
    ] {
        let (code, out, err) = voco(&ask(url, &files), &[]).await;
        assert_eq!((code, out.as_str()), (2, ""), "{url}: {err}");
        assert!(
            err.starts_with("voco: --llm-url: the server address is not valid: "),
            "{err}"
        );
        assert!(!err.contains("secret"), "{err}");
    }
    // The highest port. The recording is what is missing.
    let highest = ask("http://localhost:65535/v1", &files);
    let (code, _, err) = voco(&highest, &[]).await;
    assert_eq!(code, 1);
    assert!(err.contains("no-such.wav"), "{err}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_key_that_is_not_text_is_refused() {
    use std::os::unix::ffi::OsStringExt;

    let files = ["no-such.wav".to_owned()];
    let line = ask("http://localhost:1", &files);
    let odd =
        |name: &str| (name == "VOCO_LLM_API_KEY").then(|| OsString::from_vec(vec![b'k', 0xff]));
    let mut err = Vec::new();
    let code = voco_cli::run(line, odd, &mut Vec::new(), &mut err).await;
    assert_eq!(code, 2);
    assert!(err.starts_with(b"voco: VOCO_LLM_API_KEY is not UTF-8 text\n"));
}
