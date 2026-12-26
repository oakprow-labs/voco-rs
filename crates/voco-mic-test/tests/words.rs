use voco_mic_test::{Change, LINES, compare, words};

fn wrong(said: &str, heard: &str) -> Change {
    Change::Misheard {
        said: said.into(),
        heard: heard.into(),
    }
}

fn missing(word: &str) -> Change {
    Change::Missing(word.into())
}

fn added(word: &str) -> Change {
    Change::Added(word.into())
}

#[track_caller]
fn same(said: &str, heard: &str) {
    assert_eq!(compare(said, heard).changes, [], "{said:?} and {heard:?}");
}

#[test]
fn case_punctuation_and_spacing_do_not_count() {
    same("Turn off the light, please!", "  turn off THE light please");
    same("\"Stop,\" she said.", "'stop' she said");
    same("a well-known song", "a well known song");
}

#[test]
fn digits_and_number_words_are_the_same() {
    for (digits, spelled) in [
        ("0", "zero"),
        ("14", "fourteen"),
        ("19", "nineteen"),
        ("20", "twenty"),
        ("21", "twenty-one"),
        ("99", "ninety nine"),
        ("100", "one hundred"),
        ("101", "one hundred one"),
        ("999", "nine hundred ninety nine"),
        ("6:30", "six thirty"),
    ] {
        same(digits, spelled);
        same(spelled, digits);
    }
    assert_eq!(
        words("999 1000"),
        ["nine", "hundred", "ninety", "nine", "1000"]
    );
}

#[test]
fn a_contraction_and_its_long_form_are_the_same() {
    for (short, long) in [
        ("don't", "do not"),
        ("can't", "cannot"),
        ("can't", "can not"),
        ("won't", "will not"),
        ("shan't", "shall not"),
        ("I'm", "I am"),
        ("we're", "we are"),
        ("you've", "you have"),
        ("they'll", "they will"),
        ("it's", "it is"),
        ("that's", "that is"),
        ("what's", "what is"),
        ("there's", "there is"),
        ("here's", "here is"),
        ("where's", "where is"),
        ("who's", "who is"),
        ("how's", "how is"),
        ("he's", "he is"),
        ("she's", "she is"),
        ("let's", "let us"),
    ] {
        same(short, long);
        same(long, short);
    }
    same("don’t", "don't");
}

#[test]
fn a_possessive_is_one_word_with_or_without_its_apostrophe() {
    same("my sister's cup", "my sisters cup");
    assert_eq!(words("my sister's cup").len(), 3);
}

#[test]
fn a_changed_a_missing_and_an_added_word_are_told_apart() {
    let changes = |heard| compare("turn off the light", heard).changes;
    assert_eq!(changes("turn of the light"), [wrong("off", "of")]);
    assert_eq!(changes("turn off light"), [missing("the")]);
    assert_eq!(changes("turn off the light and"), [added("and")]);
    assert_eq!(changes("and turn off the light"), [added("and")]);
    assert_eq!(
        changes("return of light now"),
        [
            wrong("turn", "return"),
            wrong("off", "of"),
            missing("the"),
            added("now")
        ]
    );
}

#[test]
fn a_lost_first_word_does_not_make_the_rest_wrong() {
    assert_eq!(
        compare("stop the music now", "the music now").changes,
        [missing("stop")]
    );
}

#[test]
fn nothing_heard_is_every_word_missing_and_nothing_said_every_word_added() {
    let silent = compare("stop the music", "");
    assert_eq!(silent.changes, ["stop", "the", "music"].map(missing));
    assert_eq!(compare("", "hello").changes, [added("hello")]);
}

#[test]
fn the_words_said_are_counted_with_contractions_in_full() {
    assert_eq!(compare("Don't stop.", "").said, 3);
    assert_eq!(compare("25 eggs", "25 eggs").said, 3);
}

#[test]
fn changes_read_as_plain_text() {
    assert_eq!(wrong("off", "of").to_string(), "\"off\" heard as \"of\"");
    assert_eq!(missing("the").to_string(), "\"the\" missing");
    assert_eq!(added("and").to_string(), "\"and\" added");
}

/// Digits, large numbers and unusual spellings could be written in two ways and count as wrong.
#[test]
fn the_lines_can_be_written_in_one_way_only() {
    for line in LINES {
        let count = words(line).len();
        assert!((3..=10).contains(&count), "{line}: {count} words");
        assert!(
            !line.contains(|c: char| c.is_ascii_digit() || c == '-'),
            "{line}"
        );
        assert!(!line.contains("hundred"), "{line}");
    }
}
