#![allow(clippy::expect_used, clippy::panic)]

//! Transcribes ten LibriSpeech clips with the real model.
//!
//! It needs the clips in the test-data cache (`voco-fetch`) and the model files in the directory
//! that `VOCO_STT_WENET_DIR` names; without that variable it does nothing. Run it with
//! `cargo test --release`: unoptimised, the model is many times slower than speech.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use futures::executor::block_on_stream;
use futures::{StreamExt, stream};
use voco_audio::Resampler;
use voco_core::{AudioFrame, CancelToken, Stt, SttEvent};
use voco_stt_wenet::{WenetModel, WenetOptions, WenetStt};
use voco_testdata::{Cache, LicenseAllowList, Manifest, NoFetcher, Store};

const GATE: &str = "VOCO_STT_WENET_DIR";

/// The clips and what is said in them, from the transcripts of LibriSpeech (see `NOTICE`).
const CLIPS: [(&str, &str); 10] = [
    (
        "ls-1089-134686-0000",
        "he hoped there would be stew for dinner turnips and carrots and bruised potatoes and fat mutton pieces to be ladled out in thick peppered flour fattened sauce",
    ),
    (
        "ls-1284-1180-0000",
        "he wore blue silk stockings blue knee pants with gold buckles a blue ruffled waist and a jacket of bright blue braided with gold",
    ),
    (
        "ls-2094-142345-0000",
        "it is a very fine old place of red brick softened by a pale powdery lichen which has dispersed itself with happy irregularity so as to bring the red brick into terms of friendly companionship with the limestone ornaments surrounding the three gables the windows and the door place",
    ),
    (
        "ls-2830-3979-0000",
        "we want you to help us publish some leading work of luther's for the general american market will you do it",
    ),
    (
        "ls-3729-6852-0000",
        "to celebrate the arrival of her son silvia gave a splendid supper to which she had invited all her relatives and it was a good opportunity for me to make their acquaintance",
    ),
    (
        "ls-4970-29093-0000",
        "you'll never dig it out of the astor library",
    ),
    (
        "ls-5639-40744-0000",
        "eleven o'clock had struck it was a fine clear night they were the only persons on the road and they sauntered leisurely along to avoid paying the price of fatigue for the recreation provided for the toledans in their valley or on the banks of their river",
    ),
    (
        "ls-6829-68769-0000",
        "kenneth and beth refrained from telling the other girls or uncle john of old will rogers's visit but they got mister watson in the library and questioned him closely about the penalty for forging a check",
    ),
    (
        "ls-7176-88083-0000",
        "all about him was a tumult of bright and broken color scattered in broad splashes",
    ),
    (
        "ls-8455-210777-0000",
        "i remained there alone for many hours but i must acknowledge that before i left the chambers i had gradually brought myself to look at the matter in another light",
    ),
];

fn load(model: WenetModel) -> Option<WenetStt> {
    load_with(WenetOptions::default().with_model(model))
}

fn load_with(options: WenetOptions) -> Option<WenetStt> {
    let Some(dir) = std::env::var_os(GATE) else {
        eprintln!("skipped: set {GATE} to the directory of the model files to run");
        return None;
    };
    Some(WenetStt::load(PathBuf::from(dir), options).expect("the model"))
}

/// The samples of every clip, at 16 kHz.
fn clips() -> Vec<Vec<f32>> {
    let store = Store::new(
        Manifest::bundled().expect("the bundled manifest"),
        Cache::user_default().expect("a cache directory"),
        LicenseAllowList::default(),
        NoFetcher,
    );
    let load = |(id, _): &(&str, _)| {
        let audio = store.load(id).expect("the clip in the cache").audio;
        assert_eq!(audio.sample_rate, 16_000);
        audio.samples
    };
    CLIPS.iter().map(load).collect()
}

struct Heard {
    partials: Vec<(String, usize)>,
    text: String,
    span_ms: (u64, u64),
    /// From the end of the audio to the final.
    wait: Duration,
}

fn hear(stt: &WenetStt, samples: &[f32], rate: u32, frame_ms: usize) -> Heard {
    let frames: Vec<_> = samples
        .chunks(rate as usize * frame_ms / 1_000)
        .map(|frame| AudioFrame::new(frame.to_vec(), rate))
        .collect();
    // The run asks for more audio only once it has computed what it has, so the end of the
    // stream comes to it as late as at the end of live speech.
    let ended = Arc::new(Mutex::new(None));
    let end = Arc::clone(&ended);
    let audio = stream::iter(frames).chain(stream::poll_fn(move |_| {
        end.lock().expect("the lock").get_or_insert(Instant::now());
        Poll::Ready(None)
    }));
    let mut events: Vec<_> = block_on_stream(stt.run(audio.boxed(), CancelToken::new()))
        .map(|event| event.expect("no failure").kind)
        .collect();
    let received = Instant::now();
    let Some(SttEvent::Final {
        text,
        start_ms,
        end_ms,
    }) = events.pop()
    else {
        panic!("the run did not end in a final");
    };
    let partials = events.into_iter().map(|event| match event {
        SttEvent::Partial {
            text,
            stable_prefix_len,
        } => (text, stable_prefix_len),
        other => panic!("not a partial: {other:?}"),
    });
    Heard {
        partials: partials.collect(),
        text,
        span_ms: (start_ms, end_ms),
        wait: received - ended.lock().expect("the lock").expect("the end"),
    }
}

/// Words that have to be changed, added or removed to turn `heard` into `said`.
fn errors(said: &str, heard: &str) -> usize {
    let heard: Vec<_> = heard.split(' ').collect();
    let mut row: Vec<_> = (0..=heard.len()).collect();
    for (i, word) in said.split(' ').enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, other) in heard.iter().enumerate() {
            let change = diagonal + usize::from(word != *other);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[heard.len()]
}

#[test]
fn the_clips_are_transcribed_with_few_errors() {
    for model in [WenetModel::Fp32, WenetModel::Int8] {
        let Some(stt) = load(model) else { return };
        let mut wrong = 0;
        let mut waits = Vec::new();
        for (samples, (id, said)) in clips().iter().zip(CLIPS) {
            let heard = hear(&stt, samples, 16_000, 100);
            let missed = errors(said, &heard.text);
            println!("{id}: {missed} wrong in {:?}", heard.text);
            wrong += missed;
            waits.push(heard.wait);

            assert!(!heard.partials.is_empty(), "{id}");
            for (partial, stable) in &heard.partials {
                assert!(heard.text.starts_with(&partial[..*stable]), "{id}");
            }
            let length = samples.len() as u64 / 16;
            let (start, end) = heard.span_ms;
            assert!(start < end && end <= length, "{id}: {start}..{end}");
        }
        let words: usize = CLIPS.iter().map(|(_, said)| said.split(' ').count()).sum();
        waits.sort();
        println!(
            "{model:?}: {wrong} of {words} words wrong; final after {:?} (median), {:?} (worst)",
            waits[waits.len() / 2],
            waits[waits.len() - 1]
        );
        assert!(wrong <= 14, "{model:?}: {wrong} of {words} words");
    }
}

#[test]
fn the_size_of_the_frames_does_not_change_the_text() {
    let Some(stt) = load(WenetModel::Fp32) else {
        return;
    };
    for samples in &clips()[..3] {
        let [small, large] = [10, 100].map(|ms| hear(&stt, samples, 16_000, ms));
        assert_eq!(small.text, large.text);
        assert_eq!(small.partials, large.partials);
    }
}

/// Each clip ends at its last sound, at four places within a chunk. Silence after it, more than the
/// model can need, must not bring another word.
#[test]
fn the_last_word_is_heard_when_the_audio_ends_with_the_speech() {
    let Some(stt) = load(WenetModel::Fp32) else {
        return;
    };
    let mut cut = Vec::new();
    for (samples, (id, _)) in clips().iter().zip(CLIPS) {
        let end = samples.iter().rposition(|s| s.abs() > 0.02);
        let speech = &samples[..=end.expect("speech")];
        for skipped in [0, 2_560, 5_120, 7_680] {
            let speech = &speech[skipped..];
            let longer = [speech, &[0.0; 20_480]].concat();
            let [short, long] =
                [speech, &longer].map(|samples| hear(&stt, samples, 16_000, 100).text);
            if short != long {
                cut.push(format!("{id} from {skipped}: {short:?} against {long:?}"));
            }
        }
    }
    assert!(cut.is_empty(), "{} of 40: {cut:#?}", cut.len());
}

#[test]
fn audio_at_48_khz_is_heard_as_well() {
    let Some(stt) = load(WenetModel::Fp32) else {
        return;
    };
    let samples = &clips()[3];
    let mut resampler = Resampler::new(16_000, 48_000).expect("a resampler");
    let mut fast = resampler.process(samples).expect("samples");
    fast.extend(resampler.finish().expect("samples"));
    let heard = hear(&stt, &fast, 48_000, 20);
    assert!(errors(CLIPS[3].1, &heard.text) <= 2, "{:?}", heard.text);
}

#[test]
fn more_threads_hear_the_same() {
    let Some(stt) = load(WenetModel::Fp32) else {
        return;
    };
    let two = NonZeroUsize::new(2).expect("not zero");
    let two = load_with(WenetOptions::default().with_threads(two)).expect("the model");
    let samples = &clips()[5];
    let [one, two] = [stt, two].map(|stt| hear(&stt, samples, 16_000, 100).text);
    assert_eq!(one, two);
}

/// The model has positions for 200 s only; these are 310 s.
#[test]
fn a_long_utterance_is_transcribed_to_its_end() {
    let Some(stt) = load(WenetModel::Fp32) else {
        return;
    };
    let samples = clips().concat().repeat(3);
    let said = [CLIPS.map(|(_, said)| said).join(" ").as_str(); 3].join(" ");
    let heard = hear(&stt, &samples, 16_000, 100);
    let (wrong, words) = (errors(&said, &heard.text), said.split(' ').count());
    println!(
        "{} s: {wrong} of {words} words wrong",
        samples.len() / 16_000
    );
    assert!(wrong <= 44, "{wrong} of {words} words: {:?}", heard.text);
}
