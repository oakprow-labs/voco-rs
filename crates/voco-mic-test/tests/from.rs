//! `--from`: the recordings of an earlier test, tried again without a microphone.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    BEGIN, ENTER, FakeStt, LINE, READ, Scratch, Studio, all, run_and_save, spoken, summary,
};
use voco_core::Error;
use voco_mic_test::{LINES, Model, SaveFolder, SavedRecordings, run_saved};
use voco_testdata::{Audio, write_wav};

fn run_from(folder: &Path, stt: &FakeStt) -> (Result<(), String>, String) {
    let model = Model::new(stt, "another model", "Nothing is known about it.");
    let mut out = Vec::new();
    let recordings = SavedRecordings::find(folder).unwrap();
    let ended = run_saved(&recordings, &model, &mut out);
    (ended, String::from_utf8(out).unwrap())
}

fn hears(texts: &[&str]) -> FakeStt {
    FakeStt::new(texts.iter().map(|text| Ok((*text).into())))
}

/// Puts a spoken line in the folder under each of these names.
fn put(folder: &Path, names: &[&str]) {
    let audio = Audio {
        sample_rate: 44_100,
        samples: spoken(44_100),
    };
    for name in names {
        fs::write(folder.join(name), write_wav(&audio)).unwrap();
    }
}

#[test]
fn it_gives_the_model_the_same_sound_and_the_same_result_as_the_test_itself() {
    let mut texts = LINES.repeat(2);
    texts[0] = "turn of the light in kitchen";
    texts[14] = "stop the music now";
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let studio = Studio::new(&[("Microphone", 44_100)]);
    let (first, second) = (hears(&texts), hears(&texts));
    let (_, live) = run_and_save(&studio, &first, Some(&folder), all());
    let (ended, again) = run_from(&scratch.0, &second);

    assert_eq!(ended, Ok(()));
    assert_eq!(*first.got.lock().unwrap(), *second.got.lock().unwrap());
    assert!(again.contains("2 of 7 words wrong: \"off\" heard as \"of\", \"the\" missing"));
    let result = |printed| {
        let (head, result) = summary(printed).trim().split_once('\n').unwrap();
        (String::from(head), String::from(result))
    };
    let ((live_head, live), (head, again)) = (result(&live), result(&again));
    assert_eq!(again, live);
    assert!(live_head.ends_with("a fake model, 44100 Hz, channels: 1"));
    assert!(head.ends_with("another model, saved recordings, 44100 Hz"));
}

#[test]
fn lines_without_a_recording_are_left_out_and_the_others_keep_their_numbers() {
    let scratch = Scratch::new();
    put(&scratch.0, &["quiet-02.wav", "quiet-10.wav", "letter.wav"]);
    let stt = hears(&[LINES[1], LINES[9]]);
    let (ended, printed) = run_from(&scratch.0, &stt);
    assert_eq!(ended, Ok(()));
    let summary = summary(&printed);
    assert!(summary.contains("2 of 10 lines"));
    assert!(summary.contains(&format!("\n  2. {}\n  10. {}\n", LINES[1], LINES[9])));
    assert!(!summary.contains("noise round"));
}

/// How often lines were read again is not in the files.
#[test]
fn the_summary_says_how_often_lines_were_read_again_only_if_it_knows() {
    let scratch = Scratch::new();
    let folder = SaveFolder::create(&scratch.0).unwrap();
    let steps = [&BEGIN[..], &[ENTER, READ, (None, "r")], &LINE].concat();
    let studio = Studio::new(&[("Microphone", 48_000)]);
    let stt = hears(&["stop", LINES[0]]);
    let (_, live) = run_and_save(&studio, &stt, Some(&folder), steps);
    let (_, again) = run_from(&scratch.0, &FakeStt::perfect(1));
    assert!(summary(&live).contains("1 read again"));
    assert!(!summary(&again).contains("read again"));
}

/// Found out before the model is loaded, which takes a moment.
#[test]
fn a_folder_without_recordings_is_refused() {
    let scratch = Scratch::new();
    put(&scratch.0, &["letter.wav", "quiet-11.wav"]);
    let folders = ["", "missing", "letter.wav"].map(|name| scratch.0.join(name));
    for folder in folders {
        let why = SavedRecordings::find(&folder).unwrap_err();
        assert!(why.contains(&folder.display().to_string()), "{why}");
        assert!(why.contains("quiet-01.wav"), "{why}");
    }
}

/// The last line alone, so that every name is looked for.
#[test]
fn one_recording_is_enough() {
    let scratch = Scratch::new();
    put(&scratch.0, &["noise-10.wav"]);
    let (ended, printed) = run_from(&scratch.0, &hears(&[LINES[9]]));
    assert_eq!(ended, Ok(()));
    assert!(summary(&printed).contains("noise round: 0 of"));
    assert!(!summary(&printed).contains("quiet round"));
}

#[test]
fn what_is_not_such_a_recording_is_named_after_the_summary_so_far() {
    let letter = |path: PathBuf| fs::write(path, "a letter").unwrap();
    let folder = |path: PathBuf| fs::create_dir(path).unwrap();
    let not_recordings: [fn(PathBuf); 2] = [letter, folder];
    for make in not_recordings {
        let scratch = Scratch::new();
        put(&scratch.0, &["quiet-01.wav", "quiet-03.wav"]);
        make(scratch.0.join("quiet-02.wav"));
        let (ended, printed) = run_from(&scratch.0, &FakeStt::perfect(1));
        assert!(ended.unwrap_err().contains("quiet-02.wav"));
        assert!(summary(&printed).contains("1 of 10 lines"));
    }
}

#[test]
fn a_model_that_fails_ends_it_after_the_summary_so_far() {
    let scratch = Scratch::new();
    put(&scratch.0, &["quiet-01.wav", "noise-01.wav"]);
    let failure = Err(Error::Backend("out of order".into()));
    let stt = FakeStt::new([Ok(LINES[0].into()), failure]);
    let (ended, printed) = run_from(&scratch.0, &stt);
    assert!(ended.unwrap_err().contains("out of order"));
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

/// A damaged header can name a rate at which the sound for the model would not fit in memory.
#[test]
fn a_recording_below_8000_hz_is_refused_before_the_model_hears_it() {
    for (rate, refused) in [(20, true), (1_000, true), (7_992, true), (8_000, false)] {
        let scratch = Scratch::new();
        let audio = Audio {
            sample_rate: rate,
            samples: spoken(8_000),
        };
        fs::write(scratch.0.join("quiet-01.wav"), write_wav(&audio)).unwrap();
        let stt = hears(&[LINES[0]]);
        let (ended, _) = run_from(&scratch.0, &stt);
        if refused {
            let why = ended.unwrap_err();
            assert!(why.contains("quiet-01.wav"), "{why}");
            let reason = format!("its sample rate of {rate} Hz is below 8000 Hz");
            assert!(why.contains(&reason), "{why}");
        } else {
            assert_eq!(ended, Ok(()));
        }
        assert_eq!(stt.got.lock().unwrap().is_empty(), refused, "{rate}");
    }
}
