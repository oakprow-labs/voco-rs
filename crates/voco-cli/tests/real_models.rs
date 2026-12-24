//! A talk of two turns with the real speech models and a scripted language model. The questions
//! are spoken by the text-to-speech model, and what it answered is transcribed back.
//!
//! It runs on the real clock, for about 15 s, and only in a release build where the model files are:
//!
//! VOCO_STT_WENET_DIR=<directory> VOCO_PHONON_DIR=<directory> \
//!   RUSTFLAGS="-C target-cpu=x86-64-v3" \
//!   cargo test --release -p voco-cli --test real_models -- --nocapture

#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use std::path::Path;

use futures::{StreamExt, stream};
use support::{MS, RATE, binary, folder, recording_at, reply};
use voco_core::{AudioFrame, CancelToken, Event, Stt, SttEvent, Tts, TtsInput, TtsOutput, TurnId};
use voco_stt_wenet::{WenetOptions, WenetStt};
use voco_test_sse::FakeServer;
use voco_testdata::{Audio, write_wav};
use voco_tts_phonon::{PhononOptions, PhononTts};

const TURNS: [(&str, &str); 2] = [
    (
        "What is the capital of France?",
        "The capital of France is Paris.",
    ),
    (
        "How many people live there?",
        "More than two million people live in the city.",
    ),
];

/// Speaks `text` into a file, after some silence as at a real microphone.
async fn speak(tts: &PhononTts, text: &str, path: &Path) {
    let say = TtsInput::Text { delta: text.into() };
    let events = [say, TtsInput::Flush].map(|kind| Event::new(TurnId(0), 0, kind));
    let mut speech = tts.run(stream::iter(events).boxed(), CancelToken::new());
    let mut audio = Audio {
        sample_rate: 24_000,
        samples: vec![0.0; 12_000],
    };
    while let Some(event) = speech.next().await {
        if let TtsOutput::Audio { frame, .. } = event.unwrap().kind {
            assert_eq!(frame.sample_rate, audio.sample_rate);
            audio.samples.extend(frame.samples);
        }
    }
    std::fs::write(path, write_wav(&audio)).unwrap();
}

async fn transcribe(stt: &WenetStt, speech: &[f32]) -> String {
    let frame = AudioFrame::new(speech.to_vec(), RATE);
    let run = stt.run(stream::iter([frame]).boxed(), CancelToken::new());
    match run.collect::<Vec<_>>().await.pop().unwrap().unwrap().kind {
        SttEvent::Final { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

/// The parts of a recording that have more than two seconds of silence between them.
fn replies(recording: &[f32]) -> Vec<&[f32]> {
    let mut parts: Vec<(usize, usize)> = Vec::new();
    for (at, _) in recording.iter().enumerate().filter(|(_, s)| s.abs() > 0.01) {
        match parts.last_mut() {
            Some((_, end)) if at - *end <= 2000 * MS => *end = at + 1,
            _ => parts.push((at, at + 1)),
        }
    }
    parts
        .iter()
        .map(|&(from, to)| &recording[from..to])
        .collect()
}

/// The words in lower case and without punctuation, as the speech-to-text model writes them.
fn words(text: &str) -> String {
    let text = text.to_lowercase();
    text.replace(|c: char| !c.is_alphanumeric() && c != ' ', "")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn two_spoken_questions_get_spoken_answers() {
    let dirs = ["VOCO_STT_WENET_DIR", "VOCO_PHONON_DIR"].map(|name| std::env::var(name).ok());
    let [Some(stt_dir), Some(tts_dir)] = dirs else {
        println!("skipped: VOCO_STT_WENET_DIR and VOCO_PHONON_DIR are not both set");
        return;
    };
    if cfg!(debug_assertions) {
        println!("skipped: a debug build is too slow for the models, run with --release");
        return;
    }
    let folder = folder("real-models");
    let recording = folder.join("reply.wav");
    let mut line = vec!["talk".into(), "--out".into(), recording.clone().into()];
    let tts = PhononTts::open(&tts_dir, PhononOptions::default()).unwrap();
    for (n, (question, _)) in TURNS.iter().enumerate() {
        let path = folder.join(format!("q{n}.wav"));
        speak(&tts, question, &path).await;
        line.extend(["--in".into(), path.into()]);
    }
    let scripts = TURNS.map(|(_, answer)| reply(&answer.split_inclusive(' ').collect::<Vec<_>>()));
    let server = FakeServer::start_each(scripts.into()).await.unwrap();
    line.extend(["--llm-model", "scripted", "--llm-url"].map(Into::into));
    line.push(server.url().into());

    let variables = [
        ("VOCO_STT_WENET_DIR", stt_dir.as_str()),
        ("VOCO_PHONON_DIR", &tts_dir),
        ("RAYON_NUM_THREADS", "2"),
    ];
    let run = binary(&line, &variables);
    let out = String::from_utf8(run.stdout).unwrap();
    let err = String::from_utf8(run.stderr).unwrap();
    print!("{out}{err}");
    assert_eq!(run.status.code(), Some(0));

    let stt = WenetStt::load(&stt_dir, WenetOptions::default()).unwrap();
    let recording = recording_at(&recording);
    let replies = replies(&recording);
    assert_eq!(replies.len(), TURNS.len());
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 2 * TURNS.len());
    for ((&(question, answer), said), speech) in TURNS.iter().zip(lines.chunks(2)).zip(replies) {
        assert_eq!(said[0], format!("you: {}", words(question)));
        assert_eq!(said[1], format!("agent: {answer}"));
        let heard = transcribe(&stt, speech).await;
        println!("the reply sounds like: {heard}");
        assert!(heard.contains(&words(answer)), "{heard}");
    }
    let asked = server.request_nth(1).await.unwrap().body;
    let first = format!(r#""content":"{}"}}"#, words(TURNS[0].0));
    assert!(asked.contains(&first), "{asked}");
    assert!(asked.contains(TURNS[0].1), "{asked}");
}
