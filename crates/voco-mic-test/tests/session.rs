#![allow(clippy::unwrap_used)]

mod common;

use common::{BEGIN, Delivers, ENTER, FakeStt, LINE, READ, Step, Studio, run_test, spoken, tone};
use voco_core::Error;
use voco_mic_test::{LINES, words};

const BUILT_IN: (&str, u32) = ("Built-in Microphone", 48_000);
const USB: (&str, u32) = ("USB Microphone", 44_100);

fn studio() -> Studio {
    Studio::new(&[BUILT_IN])
}

fn total_words() -> usize {
    LINES.iter().map(|line| words(line).len()).sum()
}

/// The steps of a full test that goes well.
fn all() -> Vec<Step> {
    let round = LINE.repeat(LINES.len());
    [&BEGIN[..], &round, &[ENTER], &round].concat()
}

/// The part of the output that is meant to be pasted.
fn summary(printed: &str) -> &str {
    let (_, rest) = printed.split_once("--- copy from here ---").unwrap();
    rest.split_once("--- to here ---").unwrap().0
}

#[test]
fn a_perfect_reading_has_no_wrong_words_in_either_round() {
    let stt = FakeStt::perfect(2);
    let (ended, printed) = run_test(&studio(), &stt, all());
    assert_eq!(ended, Ok(()));
    let words = total_words();
    let summary = summary(&printed);
    for line in [
        format!("quiet round: 0 of {words} words wrong"),
        format!("noise round: 0 of {words} words wrong"),
        format!("both rounds: 0 of {} words wrong", 2 * words),
    ] {
        assert!(summary.contains(&line), "{line} is not in {summary}");
    }
    for line in LINES {
        assert_eq!(summary.matches(line).count(), 2, "{line}");
    }
    // At the sound check, after each line and for each round.
    let levels = printed.matches("dB above the background").count();
    assert_eq!(levels, 1 + 2 * LINES.len() + 2);
    assert!(printed.contains("The fake model is never wrong."));
    assert!(printed.contains("rough check"));
}

/// 0.15 s are cut from the end, where the key is heard.
#[test]
fn the_model_gets_the_recording_at_the_rate_it_asks_for() {
    for rate in [8_000, 16_000, 44_100, 48_000] {
        let stt = FakeStt::perfect(1);
        let steps = [&BEGIN[..], &LINE].concat();
        let (ended, _) = run_test(&Studio::new(&[("Microphone", rate)]), &stt, steps);
        assert_eq!(ended, Ok(()));
        let (got, samples) = stt.got.lock().unwrap()[0];
        assert_eq!(got, 16_000);
        assert!(
            samples.abs_diff(16_000 * 185 / 100) <= 320,
            "{rate}: {samples}"
        );
        // The microphone delivers whole steps of 10 ms, and none of the last one is lost.
        assert_eq!(samples % 160, 0, "{rate}: {samples}");
    }
}

#[test]
fn a_model_that_accepts_the_microphones_rate_gets_it_unchanged() {
    for (rates, expected) in [
        (&[16_000, 44_100][..], 44_100),
        (&[24_000, 16_000], 24_000),
        (&[], 44_100),
    ] {
        let stt = FakeStt::perfect(1).with_rates(rates);
        let steps = [&BEGIN[..], &LINE].concat();
        let (ended, _) = run_test(&Studio::new(&[("Microphone", 44_100)]), &stt, steps);
        assert_eq!(ended, Ok(()));
        assert_eq!(stt.got.lock().unwrap()[0].0, expected, "{rates:?}");
    }
}

#[test]
fn wrong_words_are_shown_and_counted_for_the_round_and_in_all() {
    let mut texts = LINES.repeat(2);
    texts[0] = "turn of the light in kitchen";
    texts[14] = "stop the music now";
    let stt = FakeStt::new(texts.into_iter().map(|text| Ok(text.into())));
    let (_, printed) = run_test(&studio(), &stt, all());
    let words = total_words();
    assert!(printed.contains("Heard: turn of the light in kitchen"));
    assert!(printed.contains("2 of 7 words wrong: \"off\" heard as \"of\", \"the\" missing"));
    assert!(printed.contains("1 of 3 words wrong: \"now\" added"));
    for line in [
        format!("quiet round: 2 of {words} words wrong (1 misheard, 1 missing, 0 added)"),
        format!("noise round: 1 of {words} words wrong (0 misheard, 0 missing, 1 added)"),
        format!("both rounds: 3 of {} words wrong", 2 * words),
        "turn of the light in kitchen".into(),
    ] {
        assert!(summary(&printed).contains(&line), "{line}: {printed}");
    }
}

#[test]
fn without_permission_it_names_the_setting_and_opens_the_microphone_again() {
    let studio = studio().delivering(&[Delivers::Zeros]);
    let steps = [
        &[ENTER, ENTER, READ, ENTER, ENTER, READ, ENTER, ENTER][..],
        &LINE,
    ]
    .concat();
    let (_, printed) = run_test(&studio, &FakeStt::perfect(1), steps);
    assert_eq!(
        printed.matches("Privacy & Security > Microphone").count(),
        1
    );
    assert_eq!(studio.opened(), [BUILT_IN.0; 2]);
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn a_microphone_that_sends_nothing_is_opened_again() {
    let studio = studio().delivering(&[Delivers::Nothing]);
    let steps = [
        &[ENTER, ENTER, READ, ENTER, ENTER, READ, ENTER, ENTER][..],
        &LINE,
    ]
    .concat();
    let (_, printed) = run_test(&studio, &FakeStt::perfect(1), steps);
    assert_eq!(printed.matches("The microphone sent nothing.").count(), 1);
    assert_eq!(studio.opened().len(), 2);
}

/// The reader talks before going on from line 1, so there is old sound when line 2 begins.
#[test]
fn an_unplugged_microphone_can_be_connected_again_in_the_middle_of_a_round() {
    let line_2 = BEGIN.len() + LINE.len();
    let studio = studio().unplugged(BUILT_IN.0, line_2..line_2 + 3);
    let too_early = [ENTER, READ, ENTER];
    let steps = [
        &BEGIN[..],
        &[ENTER, READ, READ],
        &too_early,
        &[ENTER],
        &LINE,
    ]
    .concat();
    let (ended, printed) = run_test(&studio, &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    assert_eq!(printed.matches("The microphone sent nothing.").count(), 1);
    assert_eq!(printed.matches("does not open").count(), 1);
    assert_eq!(studio.opened(), [BUILT_IN.0; 2]);
    let summary = summary(&printed);
    assert!(summary.contains("quiet round: 0 of 14 words wrong"));
    assert!(summary.contains("2 of 10 lines"));
}

/// The one that failed is not the system's own choice.
#[test]
fn enter_tries_the_same_microphone_again_when_there_is_another() {
    let microphones = Studio::new(&[BUILT_IN, USB]).delivering(&[Delivers::Zeros]);
    let failed = [(None, "2"), ENTER, READ, ENTER];
    let steps = [&failed[..], &BEGIN[1..], &LINE].concat();
    let (ended, printed) = run_test(&microphones, &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    assert_eq!(microphones.opened(), [USB.0; 2]);
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn another_microphone_can_take_over_at_the_sound_check() {
    let microphones = Studio::new(&[USB, BUILT_IN]).unplugged(USB.0, 1..usize::MAX);
    let other = [ENTER, ENTER, READ, ENTER, (None, "m")];
    let steps = [&other[..], &BEGIN, &LINE].concat();
    let (ended, printed) = run_test(&microphones, &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    assert_eq!(microphones.opened(), [USB.0, BUILT_IN.0]);
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn the_summary_has_the_format_of_each_microphone_that_was_used() {
    let line_2 = BEGIN.len() + LINE.len();
    let microphones = Studio::new(&[USB, BUILT_IN]).unplugged(USB.0, line_2..usize::MAX);
    let other = [ENTER, READ, (None, "m"), ENTER];
    let steps = [&BEGIN[..], &LINE, &other, &LINE, &LINE].concat();
    let (_, printed) = run_test(&microphones, &FakeStt::perfect(1), steps);
    let formats = "44100 Hz, channels: 1, then 48000 Hz, channels: 1\n";
    assert!(summary(&printed).contains(formats), "{printed}");
    assert!(summary(&printed).contains("3 of 10 lines"));
}

#[test]
fn a_microphone_that_does_not_start_brings_back_the_choice() {
    let microphones = Studio::new(&[USB, BUILT_IN]).delivering(&[Delivers::Failure]);
    let steps = [&[ENTER, (None, "2")][..], &BEGIN[1..], &LINE].concat();
    let (ended, printed) = run_test(&microphones, &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    assert!(printed.contains("USB Microphone does not open: in use"));
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

/// 47,999 to 16,000 Hz is a ratio that the resampler refuses.
#[test]
fn a_microphone_whose_rate_cannot_be_converted_brings_back_the_choice() {
    let microphones = Studio::new(&[("Odd Microphone", 47_999), BUILT_IN]);
    let steps = [&[ENTER, (None, "2")][..], &BEGIN[1..], &LINE].concat();
    let (ended, printed) = run_test(&microphones, &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    assert!(printed.contains("Odd Microphone does not open: "));
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn enter_pressed_twice_is_not_a_reading() {
    let steps = [&BEGIN[..], &[ENTER, ENTER], &LINE].concat();
    let stt = FakeStt::perfect(1);
    let (_, printed) = run_test(&studio(), &stt, steps);
    assert_eq!(printed.matches("That was too short.").count(), 1);
    assert_eq!(stt.got.lock().unwrap().len(), 1);
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn the_microphone_can_be_chosen_by_number() {
    let microphones = Studio::new(&[BUILT_IN, USB]);
    let steps = vec![(None, "3"), (None, "0"), (None, "x"), (None, "2")];
    let (_, printed) = run_test(&microphones, &FakeStt::perfect(0), steps);
    assert!(printed.contains("1  Built-in Microphone (the system's own choice)"));
    assert!(printed.contains("2  USB Microphone"));
    assert_eq!(printed.matches("There is no number").count(), 3);
    assert_eq!(microphones.opened(), [USB.0]);
}

#[test]
fn spaces_around_an_answer_do_not_count() {
    let microphones = Studio::new(&[BUILT_IN, USB]);
    let steps = vec![(None, " 2 "), ENTER, READ, (None, " m"), (None, " ")];
    let (ended, _) = run_test(&microphones, &FakeStt::perfect(0), steps);
    assert_eq!(ended, Ok(()));
    assert_eq!(microphones.opened(), [USB.0, BUILT_IN.0]);
}

#[test]
fn the_sound_check_can_be_repeated_or_send_back_to_the_choice() {
    let microphones = Studio::new(&[BUILT_IN, USB]);
    let again = [ENTER, READ, (None, "r")];
    let other = [ENTER, READ, (None, "m"), (None, "2")];
    let steps = [&[ENTER][..], &again, &other, &[ENTER, READ, ENTER]].concat();
    let (ended, _) = run_test(&microphones, &FakeStt::perfect(0), steps);
    assert_eq!(ended, Ok(()));
    assert_eq!(microphones.opened(), [BUILT_IN.0, USB.0]);
}

#[test]
fn it_looks_again_when_there_is_no_microphone() {
    for (studio, reason) in [
        (studio().unplugged(BUILT_IN.0, 0..1), None),
        (studio().unlisted(0..1), Some("the list is out of order")),
    ] {
        let steps = [&[ENTER, ENTER][..], &BEGIN, &LINE].concat();
        let (ended, printed) = run_test(&studio, &FakeStt::perfect(1), steps);
        assert_eq!(ended, Ok(()));
        assert_eq!(printed.matches("No microphone was found.").count(), 2);
        assert!(reason.is_none_or(|reason| printed.contains(reason)));
        assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
    }
}

#[test]
fn a_rate_below_44_100_hz_brings_a_word_about_bluetooth() {
    let warned = |rate| {
        let studio = Studio::new(&[("Headset", rate)]);
        let any_rate = FakeStt::perfect(0).with_rates(&[]);
        run_test(&studio, &any_rate, vec![ENTER])
            .1
            .contains("Bluetooth")
    };
    assert!(warned(44_099));
    assert!(!warned(44_100));
}

#[test]
fn more_than_one_channel_brings_a_word_about_mixing() {
    let warned = |channels| {
        let studio = studio().with_channels(channels);
        let (_, printed) = run_test(&studio, &FakeStt::perfect(0), vec![ENTER]);
        assert!(printed.contains(&format!("channels: {channels}")));
        printed.contains("mixed into one") && printed.contains("distortion")
    };
    assert!(warned(2));
    assert!(!warned(1));
}

#[test]
fn a_line_read_again_replaces_the_tries_before_and_is_reported() {
    let first = [ENTER, READ, (None, "R")];
    let steps = [&BEGIN[..], &first, &first, &LINE].concat();
    let stt = FakeStt::new(["stop", "stop", LINES[0]].map(|text| Ok(text.into())));
    let (_, printed) = run_test(&studio(), &stt, steps);
    let summary = summary(&printed);
    assert!(summary.contains(
        "quiet round: 0 of 7 words wrong (0 misheard, 0 missing, 0 added), 2 read again"
    ));
    assert!(!summary.contains("stop"));
}

#[test]
fn q_ends_the_test_and_keeps_what_was_read() {
    let steps = [&BEGIN[..], &LINE, &[ENTER, READ, (None, "q")]].concat();
    let (ended, printed) = run_test(&studio(), &FakeStt::perfect(1), steps);
    assert_eq!(ended, Ok(()));
    let summary = summary(&printed);
    assert!(summary.contains("quiet round: 0 of 14 words wrong"));
    assert!(summary.contains("2 of 10 lines"));
    assert!(!summary.contains("noise round"));
    assert!(!summary.contains("both rounds"));
}

#[test]
fn a_reading_given_up_counts_until_there_is_a_new_one() {
    let quit = (None, "q");
    for given_up in [&[quit][..], &[ENTER, quit], &[ENTER, ENTER, quit]] {
        let steps = [&BEGIN[..], &[ENTER, READ, (None, "r")], given_up].concat();
        let (ended, printed) = run_test(&studio(), &FakeStt::perfect(1), steps);
        assert_eq!(ended, Ok(()));
        assert!(printed.contains("copy from here"), "{given_up:?}");
        let summary = summary(&printed);
        assert!(summary.contains("quiet round: 0 of 7 words wrong"));
        assert!(summary.contains("1 of 10 lines"));
        assert!(!summary.contains("1 read again"));
    }
}

#[test]
fn q_before_the_first_line_leaves_no_summary() {
    for steps in [vec![(None, "q")], vec![ENTER, (None, "Q")], BEGIN.to_vec()] {
        let (ended, printed) = run_test(&studio(), &FakeStt::perfect(0), steps);
        assert_eq!(ended, Ok(()));
        assert!(!printed.contains("copy from here"));
    }
}

/// People name their headsets after themselves.
#[test]
fn the_summary_does_not_name_the_microphone() {
    let studio = Studio::new(&[("Ada's Headphones", 24_000)]);
    let (_, printed) = run_test(&studio, &FakeStt::perfect(2), all());
    assert!(printed.contains("Ada"));
    assert!(!summary(&printed).contains("Ada"));
    assert!(summary(&printed).contains("24000 Hz"));
}

#[test]
fn a_model_that_fails_ends_the_test_after_the_summary_so_far() {
    let steps = [&BEGIN[..], &LINE, &LINE].concat();
    let stt = FakeStt::new([
        Ok(LINES[0].into()),
        Err(Error::Backend("out of order".into())),
    ]);
    let (ended, printed) = run_test(&studio(), &stt, steps);
    assert!(ended.unwrap_err().contains("out of order"));
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

#[test]
fn a_problem_that_leaves_words_to_hear_is_shown_and_scored() {
    fn quiet(rate: u32) -> Vec<f32> {
        spoken(rate).into_iter().map(|s| s / 100.0).collect()
    }
    let steps = [&BEGIN[..], &[ENTER, (Some(quiet), ""), ENTER]].concat();
    let (_, printed) = run_test(&studio(), &FakeStt::perfect(1), steps);
    assert!(printed.contains("Very quiet."));
    assert!(summary(&printed).contains("quiet round: 0 of 7 words wrong"));
}

/// 46 dB for the first line and 26 dB for the second.
#[test]
fn a_round_gives_the_average_level_of_its_lines() {
    fn soft(rate: u32) -> Vec<f32> {
        let room = tone(rate, 0.5, 0.001);
        [&room[..], &tone(rate, 1.0, 0.02), &room].concat()
    }
    let steps = [&BEGIN[..], &LINE, &[ENTER, (Some(soft), ""), ENTER]].concat();
    let (_, printed) = run_test(&studio(), &FakeStt::perfect(1), steps);
    assert!(summary(&printed).contains("voice about 36 dB above"));
}

/// A model at 16 kHz does not hear a whistle at 12 kHz, so for it the background is still quiet.
#[test]
fn the_level_is_that_of_the_sound_the_model_gets() {
    fn with_whistle(rate: u32) -> Vec<f32> {
        assert_eq!(rate, 48_000);
        let whistle = [0.0, 0.05, 0.0, -0.05].into_iter().cycle();
        let syllable = [tone(rate, 0.1, 0.001), tone(rate, 0.1, 0.2)].concat();
        let both = syllable.repeat(10).into_iter().zip(whistle);
        both.map(|(voice, whistle)| voice + whistle).collect()
    }
    for (model_rate, shown) in [(16_000, 46), (48_000, 12)] {
        let steps = [&BEGIN[..], &[ENTER, (Some(with_whistle), ""), ENTER]].concat();
        let stt = FakeStt::perfect(1).with_rates(&[model_rate]);
        let (_, printed) = run_test(&studio(), &stt, steps);
        let level = format!("voice about {shown} dB above");
        assert!(summary(&printed).contains(&level), "{printed}");
    }
}

#[test]
fn a_line_that_the_model_ends_in_several_parts_is_heard_whole() {
    let steps = [&BEGIN[..], &LINE].concat();
    let stt = FakeStt::new([Ok("Turn off the light|in the kitchen.".into())]);
    let (_, printed) = run_test(&studio(), &stt, steps);
    assert!(printed.contains("Heard: Turn off the light in the kitchen.\nAll 7 words right."));
}

#[test]
fn a_recording_stops_after_30_seconds() {
    fn forgotten(rate: u32) -> Vec<f32> {
        [tone(rate, 4.0, 0.001), tone(rate, 27.0, 0.2)].concat()
    }
    let steps = [&BEGIN[..], &[ENTER, (Some(forgotten), ""), ENTER]].concat();
    let stt = FakeStt::perfect(1);
    let (_, printed) = run_test(&Studio::new(&[("Microphone", 16_000)]), &stt, steps);
    assert!(printed.contains("stopped by itself after 30 seconds"));
    assert!(!printed.contains("pressed Enter before the last word"));
    assert_eq!(stt.got.lock().unwrap()[0], (16_000, 480_000));
}
