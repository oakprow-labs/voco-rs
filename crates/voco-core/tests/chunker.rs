use std::time::Duration;

use proptest::prelude::*;
use voco_core::{ChunkerConfig, Phrase, TextChunker, TtsInput};

const AT: Duration = Duration::ZERO;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn run(config: ChunkerConfig, deltas: &[&str]) -> Vec<Phrase> {
    let mut chunker = TextChunker::new(config);
    let mut phrases: Vec<Phrase> = deltas.iter().flat_map(|d| chunker.push(AT, d)).collect();
    phrases.extend(chunker.flush());
    phrases
}

fn texts(phrases: &[Phrase]) -> Vec<&str> {
    phrases.iter().map(|p| p.text.as_str()).collect()
}

fn split(text: &str) -> Vec<String> {
    run(ChunkerConfig::default(), &[text])
        .into_iter()
        .map(|p| p.text)
        .collect()
}

#[test]
fn the_defaults_are_as_documented() {
    let config = ChunkerConfig::default();
    assert_eq!(config.first_clause_chars(), 5);
    assert_eq!(config.clause_chars(), 60);
    assert_eq!(config.max_chars(), 200);
    assert_eq!(config.max_idle(), ms(500));
    for word in ["dr", "mr", "mrs", "vs"] {
        assert!(config.abbreviations().iter().any(|a| a == word), "{word}");
    }
}

#[test]
fn a_sentence_ends_at_its_punctuation_and_the_space_leads_the_next_phrase() {
    assert_eq!(
        split("It works. Does it? Yes! Good"),
        ["It works.", " Does it?", " Yes!", " Good"]
    );
}

#[test]
fn a_sentence_is_emitted_as_soon_as_the_next_word_starts() {
    let mut chunker = TextChunker::default();
    assert!(chunker.push(AT, "It works.").is_empty());
    assert!(chunker.push(AT, " ").is_empty());
    assert_eq!(texts(&chunker.push(AT, "N")), ["It works."]);
}

#[test]
fn closing_quotes_and_brackets_stay_with_their_sentence() {
    assert_eq!(
        split("He said \"Stop.\" Then (see below.) Next"),
        ["He said \"Stop.\"", " Then (see below.)", " Next"]
    );
    assert_eq!(split("**Done.** Next"), ["**Done.**", " Next"]);
}

#[test]
fn a_newline_ends_a_phrase_without_punctuation() {
    assert_eq!(split("A list\nof things"), ["A list", "\nof things"]);
}

#[test]
fn abbreviations_do_not_split() {
    for text in [
        "Ask Dr. Smith today",
        "Ask MRS. Jones today",
        "Red vs. Blue today",
        "Use a tool, e.g. A hammer",
        "In the U.S. Army today",
    ] {
        let phrases = split(text);
        assert_eq!(phrases.concat(), text);
        assert!(
            phrases.iter().all(|p| !p.ends_with('.')),
            "{text}: {phrases:?}"
        );
    }
}

#[test]
fn a_word_that_only_ends_like_an_abbreviation_does_split() {
    assert_eq!(split("I saw the sdr. Then"), ["I saw the sdr.", " Then"]);
}

#[test]
fn an_empty_abbreviation_list_splits_after_them() {
    let config = ChunkerConfig::default().with_abbreviations::<[&str; 0], &str>([]);
    assert_eq!(texts(&run(config, &["Dr. Smith"])), ["Dr.", " Smith"]);
}

#[test]
fn added_abbreviations_ignore_case_and_a_final_dot() {
    let config = ChunkerConfig::default().with_abbreviations(["Zz."]);
    assert_eq!(texts(&run(config, &["The ZZ. One"])), ["The ZZ. One"]);
}

#[test]
fn initials_do_not_split_but_the_word_i_does() {
    assert_eq!(split("By J. K. Rowling"), ["By J. K. Rowling"]);
    assert_eq!(split("So do I. Then"), ["So do I.", " Then"]);
}

#[test]
fn decimals_versions_and_domains_do_not_split() {
    for text in ["Pi is 3.14 today", "Version 2.0.1 of example.com is out"] {
        assert_eq!(split(text), [text]);
    }
    let cut = run(ChunkerConfig::default(), &["Pi is 3.", "14 today"]);
    assert_eq!(texts(&cut), ["Pi is 3.14 today"]);
}

#[test]
fn a_number_ending_a_sentence_splits_but_a_list_marker_does_not() {
    assert_eq!(split("It was 1999. Then"), ["It was 1999.", " Then"]);
    assert_eq!(
        split("1. Open it\n2. Close it"),
        ["1. Open it", "\n2. Close it"]
    );
}

#[test]
fn a_short_number_after_an_earlier_cut_is_not_a_list_marker() {
    assert_eq!(
        split("How many? 5. Then we go."),
        ["How many?", " 5.", " Then we go."]
    );
    assert_eq!(split("Yes! 100. Done."), ["Yes!", " 100.", " Done."]);
    assert_eq!(split("I have 5. Then"), ["I have 5.", " Then"]);
}

#[test]
fn a_list_marker_has_up_to_three_digits_and_starts_a_line() {
    assert_eq!(split("100. Open it"), ["100. Open it"]);
    assert_eq!(split("1000. Open it"), ["1000.", " Open it"]);
    assert_eq!(split("Go\n100. Open it"), ["Go", "\n100. Open it"]);
    assert_eq!(split("Go\n1000. Open it"), ["Go", "\n1000.", " Open it"]);
    assert_eq!(split("  7. Open it"), ["  7. Open it"]);
}

#[test]
fn a_line_starts_where_the_emitted_text_ended_one() {
    let after_stall = |first: &str| {
        let mut chunker = TextChunker::default();
        chunker.push(ms(0), first);
        chunker.tick(ms(500));
        let mut phrases = chunker.push(ms(600), "5. Then");
        phrases.extend(chunker.flush());
        phrases
    };
    assert_eq!(texts(&after_stall("Steps:\n")), ["5. Then"]);
    assert_eq!(texts(&after_stall("Steps:\n  ")), ["5. Then"]);
    assert_eq!(texts(&after_stall("I have ")), ["5.", " Then"]);
}

#[test]
fn a_number_after_a_flush_or_a_clear_may_be_a_list_marker() {
    let mut chunker = TextChunker::default();
    chunker.push(AT, "One. Two");
    chunker.clear();
    assert!(chunker.push(AT, "5. Then").is_empty());
    chunker.flush();
    assert!(chunker.push(AT, "6. Then").is_empty());
}

#[test]
fn a_dot_before_a_lower_case_word_does_not_split() {
    assert_eq!(
        split("Wait... what? Approx. five"),
        ["Wait... what?", " Approx. five"]
    );
}

#[test]
fn a_first_clause_may_be_short() {
    assert_eq!(split("Sure, I can help"), ["Sure,", " I can help"]);
}

#[test]
fn the_first_clause_threshold_is_inclusive() {
    assert_eq!(split("Abcd, then"), ["Abcd,", " then"]);
    assert_eq!(split("Abc, then"), ["Abc, then"]);
}

#[test]
fn a_later_clause_splits_only_from_the_clause_length() {
    let config = || ChunkerConfig::default().with_clause_chars(10);
    let under = run(config(), &["Ok! Abcdefg, x"]);
    assert_eq!(texts(&under), ["Ok!", " Abcdefg, x"]);
    let at = run(config(), &["Ok! Abcdefgh, x"]);
    assert_eq!(texts(&at), ["Ok!", " Abcdefgh,", " x"]);
}

#[test]
fn a_comma_in_a_number_is_not_a_clause_end() {
    assert_eq!(split("About 1,000 people"), ["About 1,000 people"]);
}

#[test]
fn semicolons_colons_and_dashes_end_clauses() {
    assert_eq!(split("First; then"), ["First;", " then"]);
    assert_eq!(split("Listen: now"), ["Listen:", " now"]);
    assert_eq!(split("Listen\u{2014}now"), ["Listen\u{2014}", "now"]);
}

#[test]
fn full_width_punctuation_needs_no_space() {
    assert_eq!(
        split("你好。今天很好！走吧"),
        ["你好。", "今天很好！", "走吧"]
    );
    assert_eq!(split("他说「好。」然后"), ["他说「好。」", "然后"]);
    assert_eq!(split("今天天气很好，走吧"), ["今天天气很好，", "走吧"]);
}

#[test]
fn a_run_of_full_width_marks_stays_together() {
    assert_eq!(split("好！！然后"), ["好！！", "然后"]);
}

#[test]
fn full_width_closing_brackets_stay_with_their_sentence() {
    for closer in ['》', '】', '〉', '〕', '］', '｝'] {
        assert_eq!(
            split(&format!("好。{closer}然后")),
            [format!("好。{closer}"), "然后".to_owned()],
            "{closer}"
        );
    }
}

#[test]
fn a_double_dash_is_not_split() {
    assert_eq!(
        split("这是一个很长的句子——然后继续"),
        ["这是一个很长的句子——", "然后继续"]
    );
    let config = ChunkerConfig::default()
        .with_first_clause_chars(100)
        .with_max_chars(5);
    assert_eq!(texts(&run(config, &["a bc——de"])), ["a", " bc——", "de"]);
}

#[test]
fn arabic_and_devanagari_marks_end_sentences() {
    for mark in [
        '\u{061D}', '\u{061E}', '\u{061F}', '\u{06D4}', '\u{0964}', '\u{0965}',
    ] {
        assert_eq!(
            split(&format!("ab{mark} cd")),
            [format!("ab{mark}"), " cd".to_owned()],
            "{mark:?}"
        );
        let attached = format!("ab{mark}cd");
        assert_eq!(split(&attached), [attached.as_str()], "{mark:?}");
    }
}

#[test]
fn a_phrase_of_exactly_the_maximum_is_not_cut() {
    let config = || ChunkerConfig::default().with_max_chars(8);
    assert_eq!(texts(&run(config(), &["abcd efg"])), ["abcd efg"]);
    assert_eq!(texts(&run(config(), &["abcd efgh"])), ["abcd", " efgh"]);
}

#[test]
fn an_over_long_phrase_is_cut_at_a_clause_before_a_word() {
    let config = ChunkerConfig::default()
        .with_first_clause_chars(100)
        .with_max_chars(12);
    assert_eq!(
        texts(&run(config, &["ab, cd ef gh ijk"])),
        ["ab,", " cd ef gh", " ijk"]
    );
}

#[test]
fn a_word_longer_than_the_maximum_is_cut_between_characters() {
    let config = ChunkerConfig::default().with_max_chars(3);
    assert_eq!(texts(&run(config, &["ééééééé"])), ["ééé", "ééé", "é"]);
}

#[test]
fn a_maximum_of_zero_is_taken_as_one() {
    let config = ChunkerConfig::default().with_max_chars(0);
    assert_eq!(config.max_chars(), 1);
    assert_eq!(texts(&run(config, &["ab"])), ["a", "b"]);
}

#[test]
fn a_stalled_stream_is_emitted_at_the_idle_limit() {
    let mut chunker = TextChunker::default();
    assert_eq!(chunker.deadline(), None);
    chunker.push(ms(100), "Let me");
    chunker.push(ms(300), " check");
    assert_eq!(chunker.deadline(), Some(ms(800)));
    assert_eq!(chunker.tick(ms(799)), None);
    let phrase = chunker.tick(ms(800)).map(|p| (p.text, p.range));
    assert_eq!(phrase, Some(("Let me check".to_owned(), 0..12)));
    assert_eq!(chunker.tick(ms(2_000)), None);
    assert_eq!(chunker.deadline(), None);
}

#[test]
fn an_empty_delta_does_not_put_off_the_idle_limit() {
    let mut chunker = TextChunker::default();
    chunker.push(ms(0), "Hi");
    chunker.push(ms(400), "");
    assert_eq!(chunker.deadline(), Some(ms(500)));
}

#[test]
fn white_space_alone_is_never_emitted_by_the_clock() {
    let mut chunker = TextChunker::default();
    chunker.push(ms(0), " \n");
    assert_eq!(chunker.deadline(), None);
    assert_eq!(chunker.tick(ms(10_000)), None);
}

#[test]
fn white_space_alone_is_not_flushed_and_leads_the_next_phrase() {
    let mut chunker = TextChunker::default();
    chunker.push(ms(0), "Hi");
    chunker.tick(ms(500));
    chunker.push(ms(600), " ");
    assert_eq!(chunker.flush(), None);
    chunker.push(ms(700), "there");
    let next = chunker.flush().map(|p| (p.text, p.range));
    assert_eq!(next, Some((" there".to_owned(), 2..8)));
}

#[test]
fn white_space_that_would_fill_a_phrase_goes_with_the_next_text() {
    let cut = |text: &str| {
        let config = ChunkerConfig::default().with_max_chars(3);
        run(config, &[text])
            .into_iter()
            .map(|p| p.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(cut("  abc"), ["  a", "bc"]);
    assert_eq!(cut("   abcd"), ["   abc", "d"]);
    assert_eq!(cut("        ab"), ["        ab"]);
    assert_eq!(cut("ab        cd"), ["ab", "        cd"]);
    assert_eq!(cut("ab        "), ["ab"]);
}

#[test]
fn a_clock_that_goes_back_or_an_endless_limit_emits_nothing() {
    let mut chunker = TextChunker::default();
    chunker.push(ms(1_000), "Hi");
    assert_eq!(chunker.tick(ms(0)), None);
    let mut never = TextChunker::new(ChunkerConfig::default().with_max_idle(Duration::MAX));
    never.push(ms(1), "Hi");
    assert_eq!(never.deadline(), None);
    assert_eq!(never.tick(Duration::MAX), None);
}

#[test]
fn flush_emits_the_rest_once_and_keeps_the_offsets() {
    let mut chunker = TextChunker::default();
    chunker.push(AT, "Sure");
    let first = chunker.flush().map(|p| p.range);
    assert_eq!(first, Some(0..4));
    assert_eq!(chunker.flush(), None);
    chunker.push(AT, "é");
    assert_eq!(chunker.flush().map(|p| p.range), Some(4..6));
}

#[test]
fn after_a_flush_the_next_clause_may_be_short_again() {
    let mut chunker = TextChunker::default();
    chunker.push(AT, "Checking");
    chunker.flush();
    assert_eq!(texts(&chunker.push(AT, "Right, so")), ["Right,"]);
}

#[test]
fn clear_drops_the_text_and_restarts_the_offsets() {
    let mut chunker = TextChunker::default();
    chunker.push(AT, "One. Two");
    chunker.clear();
    assert_eq!(chunker.flush(), None);
    assert_eq!(texts(&chunker.push(AT, "Sure, yes")), ["Sure,"]);
    assert_eq!(chunker.flush().map(|p| p.range), Some(5..9));
}

#[test]
fn after_a_clear_the_next_clause_may_be_short_again() {
    let mut chunker = TextChunker::default();
    chunker.push(AT, "One. Two");
    chunker.clear();
    assert_eq!(texts(&chunker.push(AT, "Sure, yes")), ["Sure,"]);
}

#[test]
fn a_phrase_is_one_tts_text_input() {
    let phrase = run(ChunkerConfig::default(), &["Hello"]).remove(0);
    assert_eq!(
        TtsInput::from(phrase),
        TtsInput::Text {
            delta: "Hello".to_owned()
        }
    );
}

fn awkward_text() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "a",
        "B",
        "I",
        "é",
        "1",
        "42",
        " ",
        "  ",
        "\n",
        ".",
        "...",
        "!",
        "?",
        ",",
        ";",
        ":",
        "\"",
        ")",
        "(",
        "\u{2014}",
        "\u{2014}\u{2014}",
        "。",
        "，",
        "」",
        "》",
        "\u{061F}",
        "Dr",
        "e.g",
        "👍",
        "\u{301}",
        "\r\n",
        "        ",
    ]);
    prop::collection::vec(piece, 0..80).prop_map(|pieces| pieces.concat())
}

fn small_config() -> impl Strategy<Value = ChunkerConfig> {
    (0usize..8, 0usize..20, 0usize..30).prop_map(|(first, clause, max)| {
        ChunkerConfig::default()
            .with_first_clause_chars(first)
            .with_clause_chars(clause)
            .with_max_chars(max)
    })
}

fn cut<'a>(text: &'a str, at: &[prop::sample::Index]) -> Vec<&'a str> {
    let bounds: Vec<usize> = (0..=text.len())
        .filter(|&i| text.is_char_boundary(i))
        .collect();
    let mut ends: Vec<usize> = at.iter().map(|i| bounds[i.index(bounds.len())]).collect();
    ends.push(text.len());
    ends.sort_unstable();
    let mut start = 0;
    ends.into_iter()
        .map(|end| &text[std::mem::replace(&mut start, end)..end])
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn any_cut_into_deltas_gives_the_same_phrases_and_the_exact_text(
        text in awkward_text(),
        at in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        config in small_config(),
    ) {
        let whole = run(config.clone(), &[&text]);
        let pieces = run(config.clone(), &cut(&text, &at));
        prop_assert_eq!(&whole, &pieces);
        let joined = texts(&whole).concat();
        prop_assert!(text.starts_with(&joined));
        prop_assert!(text[joined.len()..].trim().is_empty());
        let max = config.max_chars();
        let mut end = 0;
        for phrase in &whole {
            prop_assert_eq!(phrase.range.start, end);
            end = phrase.range.end;
            prop_assert_eq!(&text[phrase.range.clone()], phrase.text.as_str());
            prop_assert!(!phrase.text.trim().is_empty());
            let chars = phrase.text.chars().count();
            let blank = chars - phrase.text.trim_start().chars().count();
            prop_assert!(chars <= max || (blank >= max && chars - blank <= max));
        }
        prop_assert_eq!(end, joined.len());
    }

    #[test]
    fn ticks_between_deltas_never_lose_or_repeat_text(
        text in awkward_text(),
        at in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        ticks in prop::collection::vec(any::<bool>(), 21),
        config in small_config(),
    ) {
        let mut chunker = TextChunker::new(config);
        let mut phrases = Vec::new();
        for (step, (delta, tick)) in cut(&text, &at).into_iter().zip(ticks).enumerate() {
            let now = ms(step as u64 * 1_000);
            phrases.extend(chunker.push(now, delta));
            if tick {
                phrases.extend(chunker.tick(now + ms(500)));
            }
        }
        phrases.extend(chunker.flush());
        prop_assert!(phrases.iter().all(|p| !p.text.trim().is_empty()));
        let joined = texts(&phrases).concat();
        prop_assert!(text.starts_with(&joined));
        prop_assert!(text[joined.len()..].trim().is_empty());
    }
}
