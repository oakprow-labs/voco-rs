mod common;

use common::{spoken, tone};
use voco_mic_test::Problem::{Clipped, EndCut, PureSilence, Quiet, StartCut, TooShort};
use voco_mic_test::{Problem, above_background_db, check};

const RATE: u32 = 48_000;

fn problems(samples: &[f32]) -> Vec<Problem> {
    check(samples, RATE)
}

fn amplitude(db: f32) -> f32 {
    10_f32.powf(db / 20.0) * std::f32::consts::SQRT_2
}

#[test]
fn a_line_read_well_has_no_problems_at_any_usual_rate() {
    for rate in [8_000, 16_000, 24_000, 44_100, 48_000, 96_000] {
        assert_eq!(check(&spoken(rate), rate), [], "{rate}");
    }
}

#[test]
fn a_recording_below_the_smallest_16_bit_step_is_pure_silence() {
    let mut samples = vec![0.0; RATE as usize];
    assert_eq!(problems(&samples), [PureSilence]);
    samples[100] = -0.999 / 32_768.0;
    assert_eq!(problems(&samples), [PureSilence]);
    samples[100] = -1.0 / 32_768.0;
    assert!(!problems(&samples).contains(&PureSilence));
}

#[test]
fn half_a_second_is_long_enough_and_a_sample_less_is_not() {
    let samples = tone(RATE, 0.5, 0.2);
    assert_eq!(samples.len(), 24_000);
    assert!(!problems(&samples).contains(&TooShort));
    assert_eq!(problems(&samples[1..]), [TooShort]);
    assert_eq!(problems(&[]), [TooShort]);
}

#[test]
fn speech_under_the_limit_is_quiet() {
    let at = |db| {
        problems(
            &[
                tone(RATE, 0.5, 0.0),
                tone(RATE, 1.0, amplitude(db)),
                tone(RATE, 0.5, 0.0),
            ]
            .concat(),
        )
    };
    assert_eq!(at(-44.9), []);
    assert_eq!(at(-45.1), [Quiet]);
}

#[test]
fn one_sample_in_a_thousand_at_full_scale_is_clipping_and_fewer_are_not() {
    let with_peaks = |count: usize, height| {
        let mut samples = spoken(RATE);
        assert_eq!(samples.len(), 96_000);
        samples[30_000..][..count].fill(height);
        problems(&samples)
    };
    assert_eq!(with_peaks(95, -0.99), []);
    assert_eq!(with_peaks(96, -0.99), [Clipped]);
    assert_eq!(with_peaks(96, -0.989), []);
}

#[test]
fn speech_that_runs_into_an_end_of_the_recording_is_reported() {
    let samples = spoken(RATE);
    let from = |seconds: f32| (RATE as f32 * seconds) as usize;
    assert_eq!(problems(&samples[from(0.5)..]), [StartCut]);
    assert_eq!(problems(&samples[..from(1.5)]), [EndCut]);
    // A pause that is just long enough is no problem, and neither is the click of a key.
    assert_eq!(problems(&samples[from(0.44)..]), []);
    assert_eq!(problems(&samples[..from(1.56)]), []);
    let click = tone(RATE, 0.05, 0.2);
    assert_eq!(problems(&[&click, &samples[..], &click].concat()), []);
    // Twice as long is no click any more.
    let word = tone(RATE, 0.1, 0.2);
    assert_eq!(problems(&[&word, &samples[..]].concat()), [StartCut]);
    assert_eq!(problems(&[&samples[..], &word].concat()), [EndCut]);
}

/// In loud noise the check cannot tell speech from background, so it does not guess.
#[test]
fn the_ends_are_judged_only_when_speech_stands_out_from_the_background() {
    let read = |above: f32| {
        let speech = tone(RATE, 1.0, amplitude(-20.0));
        problems(&[speech, tone(RATE, 1.0, amplitude(-20.0 - above))].concat())
    };
    assert_eq!(read(12.1), [StartCut]);
    assert_eq!(read(11.9), []);
}

#[test]
fn the_distance_between_speech_and_background_is_measured() {
    let samples = [
        tone(RATE, 1.0, amplitude(-60.0)),
        tone(RATE, 1.0, amplitude(-25.0)),
    ]
    .concat();
    let above = above_background_db(&samples, RATE);
    assert!((above - 35.0).abs() < 0.2, "{above}");
    assert_eq!(above_background_db(&samples[..100], RATE), 0.0);
}

/// 100 frames from -100 to -50.5 dB, half a dB apart. The background is the 10th
/// from below and the speech the 95th.
#[test]
fn one_frame_in_ten_is_background_and_one_in_twenty_is_louder_than_speech() {
    let levels = (0..100_u8).map(|n| f32::from(n).mul_add(0.5, -100.0));
    let mut frames: Vec<_> = levels
        .map(|db| [10_f32.powf(db / 20.0); RATE as usize / 20])
        .collect();
    frames.rotate_left(30);
    let samples = frames.concat();
    let above = above_background_db(&samples, RATE);
    assert!((above - 42.5).abs() < 0.1, "{above}");
}

#[test]
fn only_a_recording_without_speech_is_unusable() {
    use Problem::{Full, NothingArrived};
    for problem in [NothingArrived, PureSilence, TooShort] {
        assert!(problem.is_unusable(), "{problem}");
    }
    for problem in [Quiet, Clipped, StartCut, EndCut, Full] {
        assert!(!problem.is_unusable(), "{problem}");
    }
}

#[test]
fn pure_silence_names_the_setting_to_open() {
    let text = PureSilence.to_string();
    assert!(
        text.contains("System Settings > Privacy & Security > Microphone"),
        "{text}"
    );
}

/// macOS ends the sound of a microphone also when its rate is changed.
#[test]
fn a_microphone_that_sent_nothing_may_be_unplugged_or_changed_by_another_program() {
    let text = Problem::NothingArrived.to_string();
    for cause in ["unplugged", "another program"] {
        assert!(text.contains(cause), "{text}");
    }
}
