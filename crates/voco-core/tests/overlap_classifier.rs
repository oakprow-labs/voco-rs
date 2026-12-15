use voco_core::{OverlapClass, OverlapClassifier, OverlapConfig};

const WORDS: usize = 3;
const SPEECH_MS: u64 = 500;
const TIMEOUT_MS: u64 = 2_000;

fn classifier() -> OverlapClassifier {
    OverlapClassifier::new(
        OverlapConfig::default()
            .with_min_words(WORDS)
            .with_min_speech_ms(SPEECH_MS)
            .with_resume_timeout_ms(TIMEOUT_MS)
            .with_backchannels(["mm-hm", "yeah", "uh-huh"]),
    )
}

#[test]
fn the_defaults_are_three_words_half_a_second_and_two_seconds() {
    let config = OverlapConfig::default();
    assert_eq!(config.min_words(), 3);
    assert_eq!(config.min_speech_ms(), 500);
    assert_eq!(config.resume_timeout_ms(), 2_000);
    for word in ["mm-hm", "yeah", "uh-huh", "okay", "right"] {
        assert!(
            config.backchannels().iter().any(|known| known == word),
            "{word} is a default backchannel"
        );
    }
}

#[test]
fn backchannels_are_stored_in_lower_case() {
    let config = OverlapConfig::default().with_backchannels(["Mm-Hm", "YEAH"]);
    assert_eq!(config.backchannels(), ["mm-hm", "yeah"]);
}

#[test]
fn the_classifier_keeps_its_config() {
    assert_eq!(classifier().config().min_words(), WORDS);
}

#[test]
fn word_count_at_the_threshold_interrupts_while_still_speaking() {
    let c = classifier();
    assert_eq!(
        c.classify("wait stop that", 10, false, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn word_count_just_over_the_threshold_interrupts() {
    let c = classifier();
    assert_eq!(
        c.classify("wait stop that now", 10, false, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn word_count_just_under_the_threshold_waits_while_short_speech_continues() {
    let c = classifier();
    assert_eq!(c.classify("wait stop", 10, false, 0), None);
}

#[test]
fn backchannel_words_at_the_threshold_interrupt() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah yeah yeah", 300, true, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn backchannel_words_just_under_the_threshold_are_a_backchannel() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah yeah", 300, true, 0),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn a_backchannel_is_decided_only_when_the_speech_stops() {
    let c = classifier();
    assert_eq!(c.classify("mm-hm", 300, false, 0), None);
    assert_eq!(c.classify("mm-hm", SPEECH_MS, false, 0), None);
    assert_eq!(
        c.classify("mm-hm", 300, true, 0),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn backchannels_match_without_case_or_punctuation() {
    let c = classifier();
    assert_eq!(
        c.classify(" Mm-hm. ", 300, true, 0),
        Some(OverlapClass::Backchannel)
    );
    assert_eq!(
        c.classify("Yeah, uh-huh!", 300, true, 0),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn punctuation_alone_is_no_word() {
    let c = classifier();
    assert_eq!(c.classify(" ... ", 100, true, 0), Some(OverlapClass::Noise));
}

#[test]
fn another_word_interrupts_at_the_speech_threshold() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", SPEECH_MS, false, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn another_word_just_over_the_speech_threshold_interrupts() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", SPEECH_MS + 1, false, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn another_word_just_under_the_speech_threshold_waits_while_speaking() {
    let c = classifier();
    assert_eq!(c.classify("stop", SPEECH_MS - 1, false, 0), None);
}

#[test]
fn another_word_interrupts_when_short_speech_stops() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", 200, true, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn a_backchannel_mixed_with_another_word_interrupts_when_it_stops() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah but", 300, true, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn a_short_sound_without_words_is_noise_when_it_stops() {
    let c = classifier();
    assert_eq!(c.classify("", 100, true, 0), Some(OverlapClass::Noise));
    assert_eq!(
        c.classify("", SPEECH_MS - 1, true, 0),
        Some(OverlapClass::Noise)
    );
}

#[test]
fn a_sound_without_words_waits_while_it_lasts() {
    let c = classifier();
    assert_eq!(c.classify("", 100, false, 0), None);
    assert_eq!(c.classify("", 10_000, false, TIMEOUT_MS - 1), None);
}

#[test]
fn a_confirmed_sound_without_words_waits_for_the_timeout() {
    let c = classifier();
    assert_eq!(c.classify("", SPEECH_MS, true, 0), None);
    assert_eq!(c.classify("", SPEECH_MS + 1, true, 0), None);
    assert_eq!(c.classify("", SPEECH_MS, true, TIMEOUT_MS - 1), None);
}

#[test]
fn a_confirmed_sound_without_words_is_noise_at_the_timeout() {
    let c = classifier();
    assert_eq!(
        c.classify("", SPEECH_MS, true, TIMEOUT_MS),
        Some(OverlapClass::Noise)
    );
    assert_eq!(
        c.classify("", SPEECH_MS, true, TIMEOUT_MS + 1),
        Some(OverlapClass::Noise)
    );
}

#[test]
fn words_arriving_before_the_timeout_still_interrupt() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", 800, true, TIMEOUT_MS - 1),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn zero_minimum_words_interrupts_on_any_sound() {
    let c = OverlapClassifier::new(OverlapConfig::default().with_min_words(0));
    assert_eq!(
        c.classify("", 1, false, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn zero_timeout_resumes_a_confirmed_sound_as_soon_as_it_stops() {
    let c = OverlapClassifier::new(OverlapConfig::default().with_resume_timeout_ms(0));
    assert_eq!(c.classify("", 900, true, 0), Some(OverlapClass::Noise));
}

#[test]
fn an_empty_backchannel_list_makes_every_word_count() {
    let c =
        OverlapClassifier::new(OverlapConfig::default().with_backchannels(Vec::<String>::new()));
    assert_eq!(
        c.classify("mm-hm", 300, true, 0),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn a_confirmed_sound_still_going_waits_just_under_the_timeout() {
    let c = classifier();
    assert_eq!(
        c.classify("", SPEECH_MS + TIMEOUT_MS - 1, false, TIMEOUT_MS - 1),
        None
    );
}

#[test]
fn a_confirmed_sound_still_going_is_noise_at_the_timeout() {
    let c = classifier();
    assert_eq!(
        c.classify("", SPEECH_MS + TIMEOUT_MS, false, TIMEOUT_MS),
        Some(OverlapClass::Noise)
    );
    assert_eq!(
        c.classify("", SPEECH_MS + TIMEOUT_MS + 1, false, TIMEOUT_MS + 1),
        Some(OverlapClass::Noise)
    );
}

#[test]
fn time_since_confirmation_is_ignored_before_confirmation() {
    let c = classifier();
    assert_eq!(c.classify("", SPEECH_MS - 1, false, TIMEOUT_MS), None);
}

#[test]
fn default_backchannels_match_common_transcript_spellings() {
    let c = OverlapClassifier::default();
    for text in [
        "mm-hm", "mm-hmm", "mmhmm", "Mm hmm.", "mhmm", "uh-huh", "uh huh", "Uh huh!", "uhhuh",
    ] {
        assert_eq!(
            c.classify(text, 300, true, 0),
            Some(OverlapClass::Backchannel),
            "{text}"
        );
    }
}

#[test]
fn the_parts_of_a_backchannel_alone_are_not_backchannels() {
    let c = OverlapClassifier::default();
    for text in ["uh", "huh", "uh wait"] {
        assert_eq!(
            c.classify(text, 300, true, 0),
            Some(OverlapClass::Interruption),
            "{text}"
        );
    }
}

#[test]
fn a_custom_backchannel_matches_with_or_without_hyphens_and_spaces() {
    let c = OverlapClassifier::new(OverlapConfig::default().with_backchannels(["uh huh"]));
    for text in ["uh huh", "uh-huh", "uhhuh"] {
        assert_eq!(
            c.classify(text, 300, true, 0),
            Some(OverlapClass::Backchannel),
            "{text}"
        );
    }
}
