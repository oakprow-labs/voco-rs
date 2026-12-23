//! The backend with the real model. Run it in a release build, with the four model files in a
//! directory:
//!
//! VOCO_PHONON_DIR=<directory> cargo test --release -p voco-tts-phonon --test real_model -- --nocapture

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Instant;

use futures::executor::block_on;
use futures::{FutureExt, StreamExt, stream};
use voco_core::{
    CancelToken, Event, EventStream, HeardTextTracker, PlayedUpTo, Tts, TtsInput, TtsOutput, TurnId,
};
use voco_tts_phonon::{BUILT_WITHOUT_AVX2, PhononOptions, PhononTts};

const SENTENCE: &str =
    "The meeting with Doctor Alvarez is on Tuesday at three thirty in the afternoon.";
const PARAGRAPH: &str = "I checked the calendar for you. There are two meetings tomorrow \
    morning, and the first one starts at nine. After lunch you are free until four, so that \
    would be a good time to call your sister.";

fn start(tts: &PhononTts, texts: &[&str], token: CancelToken) -> EventStream<TtsOutput> {
    let mut input: Vec<_> = texts
        .iter()
        .map(|&delta| TtsInput::Text {
            delta: delta.into(),
        })
        .collect();
    input.push(TtsInput::Flush);
    let events: Vec<_> = (0..)
        .zip(input)
        .map(|(seq, kind)| Event::new(TurnId(0), seq, kind))
        .collect();
    tts.run(stream::iter(events).boxed(), token)
}

/// Speaks `texts` to the end and returns the samples, having checked their form and order.
fn speak(tts: &PhononTts, texts: &[&str]) -> Vec<f32> {
    let asked = Instant::now();
    let mut heard = HeardTextTracker::new();
    texts.iter().for_each(|text| heard.push_text(text));
    let mut samples = Vec::new();
    let mut done = false;
    let run = start(tts, texts, CancelToken::new());
    for (seq, event) in (0..).zip(futures::executor::block_on_stream(run)) {
        let event = event.unwrap();
        assert_eq!((event.turn_id, event.seq), (TurnId(0), seq));
        assert!(!done, "an event after the end");
        match event.kind {
            TtsOutput::Audio {
                frame,
                covers_text_range,
            } => {
                if samples.is_empty() {
                    println!("first audio after {:?}", asked.elapsed());
                }
                assert_eq!(frame.sample_rate, 24_000);
                assert!(frame.samples.iter().all(|s| (-1.0..=1.0).contains(s)));
                heard
                    .push_audio(frame.samples.len(), covers_text_range)
                    .unwrap();
                samples.extend(frame.samples);
            }
            TtsOutput::Done => done = true,
            other => panic!("{other:?}"),
        }
    }
    assert!(done);
    let seconds = samples.len() as f32 / 24_000.0;
    println!("{seconds:.2} s of audio in {:?}", asked.elapsed());
    let played = PlayedUpTo(samples.len() as u64);
    assert_eq!(heard.heard_text(played), texts.concat());
    samples
}

#[test]
fn the_real_model_speaks_and_stops() {
    let Some(dir) = std::env::var_os("VOCO_PHONON_DIR") else {
        println!("skipped: VOCO_PHONON_DIR is not set");
        return;
    };
    println!("built without AVX2: {BUILT_WITHOUT_AVX2}");
    let opening = Instant::now();
    let tts = PhononTts::open(&dir, PhononOptions::default()).unwrap();
    println!("opened in {:?}", opening.elapsed());

    let samples = speak(&tts, &[SENTENCE]);
    let seconds = samples.len() as f32 / 24_000.0;
    assert!((2.0..=8.0).contains(&seconds), "{seconds} s");
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    assert!(power.sqrt() > 0.01, "nearly silent: {}", power.sqrt());

    // Between two phrases, the emoji of blood type A and a dingbat 1: both count as letters or
    // digits, but the model reads neither. Then text that it could refuse.
    speak(
        &tts,
        &["Sure.", " \u{1f170}\u{fe0f}", " \u{2776}", " One moment."],
    );
    speak(
        &tts,
        &["**Bold** `x`, 50%", " caf\u{e9} \u{4f60}\u{597d} 7"],
    );

    let token = CancelToken::new();
    let mut run = start(&tts, &[PARAGRAPH], token.clone());
    for _ in 0..3 {
        assert!(block_on(run.next()).unwrap().is_ok());
    }
    token.cancel();
    let cancelled = Instant::now();
    assert!(run.next().now_or_never().unwrap().is_none());
    println!("stopped in {:?}", cancelled.elapsed());
    let usual = speak(&tts, &["All right."]);
    assert!(run.next().now_or_never().unwrap().is_none());

    // About 0.04 apart here; two readings at one temperature were less than 0.01 apart.
    let options = PhononOptions::default().with_temperature(0.0);
    let likeliest = speak(&PhononTts::open(&dir, options).unwrap(), &["All right."]);
    let squares = usual.iter().zip(&likeliest).map(|(a, b)| (a - b).powi(2));
    let apart = (squares.sum::<f32>() / usual.len() as f32).sqrt();
    assert!(apart > 0.02, "the temperature changed nothing: {apart}");
}
