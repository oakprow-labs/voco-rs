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
        c.classify("wait stop that", 10, None),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn word_count_just_over_the_threshold_interrupts() {
    let c = classifier();
    assert_eq!(
        c.classify("wait stop that now", 10, None),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn word_count_just_under_the_threshold_waits_while_short_speech_continues() {
    let c = classifier();
    assert_eq!(c.classify("wait stop", 10, None), None);
}

#[test]
fn backchannel_words_at_the_threshold_interrupt() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah yeah yeah", 300, Some(0)),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn backchannel_words_just_under_the_threshold_are_a_backchannel() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah yeah", 300, Some(0)),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn a_backchannel_is_decided_only_when_the_speech_stops() {
    let c = classifier();
    assert_eq!(c.classify("mm-hm", 300, None), None);
    assert_eq!(c.classify("mm-hm", SPEECH_MS, None), None);
    assert_eq!(
        c.classify("mm-hm", 300, Some(0)),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn backchannels_match_without_case_or_punctuation() {
    let c = classifier();
    assert_eq!(
        c.classify(" Mm-hm. ", 300, Some(0)),
        Some(OverlapClass::Backchannel)
    );
    assert_eq!(
        c.classify("Yeah, uh-huh!", 300, Some(0)),
        Some(OverlapClass::Backchannel)
    );
}

#[test]
fn punctuation_alone_is_no_word() {
    let c = classifier();
    assert_eq!(c.classify(" ... ", 100, Some(0)), Some(OverlapClass::Noise));
}

#[test]
fn another_word_interrupts_at_the_speech_threshold() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", SPEECH_MS, None),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn another_word_just_over_the_speech_threshold_interrupts() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", SPEECH_MS + 1, None),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn another_word_just_under_the_speech_threshold_waits_while_speaking() {
    let c = classifier();
    assert_eq!(c.classify("stop", SPEECH_MS - 1, None), None);
}

#[test]
fn another_word_interrupts_when_short_speech_stops() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", 200, Some(0)),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn a_backchannel_mixed_with_another_word_interrupts_when_it_stops() {
    let c = classifier();
    assert_eq!(
        c.classify("yeah but", 300, Some(0)),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn a_short_sound_without_words_is_noise_when_it_stops() {
    let c = classifier();
    assert_eq!(c.classify("", 100, Some(0)), Some(OverlapClass::Noise));
    assert_eq!(
        c.classify("", SPEECH_MS - 1, Some(0)),
        Some(OverlapClass::Noise)
    );
}

#[test]
fn a_sound_without_words_waits_while_it_lasts() {
    let c = classifier();
    assert_eq!(c.classify("", 100, None), None);
    assert_eq!(c.classify("", 10_000, None), None);
}

#[test]
fn a_confirmed_sound_without_words_waits_for_the_timeout() {
    let c = classifier();
    assert_eq!(c.classify("", SPEECH_MS, Some(0)), None);
    assert_eq!(c.classify("", SPEECH_MS + 1, Some(0)), None);
    assert_eq!(c.classify("", SPEECH_MS, Some(TIMEOUT_MS - 1)), None);
}

#[test]
fn a_confirmed_sound_without_words_is_noise_at_the_timeout() {
    let c = classifier();
    assert_eq!(
        c.classify("", SPEECH_MS, Some(TIMEOUT_MS)),
        Some(OverlapClass::Noise)
    );
    assert_eq!(
        c.classify("", SPEECH_MS, Some(TIMEOUT_MS + 1)),
        Some(OverlapClass::Noise)
    );
}

#[test]
fn words_arriving_before_the_timeout_still_interrupt() {
    let c = classifier();
    assert_eq!(
        c.classify("stop", 800, Some(TIMEOUT_MS - 1)),
        Some(OverlapClass::Interruption)
    );
}

#[test]
fn zero_minimum_words_interrupts_on_any_sound() {
    let c = OverlapClassifier::new(OverlapConfig::default().with_min_words(0));
    assert_eq!(c.classify("", 1, None), Some(OverlapClass::Interruption));
}

#[test]
fn zero_timeout_resumes_a_confirmed_sound_as_soon_as_it_stops() {
    let c = OverlapClassifier::new(OverlapConfig::default().with_resume_timeout_ms(0));
    assert_eq!(c.classify("", 900, Some(0)), Some(OverlapClass::Noise));
}

#[test]
fn an_empty_backchannel_list_makes_every_word_count() {
    let c =
        OverlapClassifier::new(OverlapConfig::default().with_backchannels(Vec::<String>::new()));
    assert_eq!(
        c.classify("mm-hm", 300, Some(0)),
        Some(OverlapClass::Interruption)
    );
}
