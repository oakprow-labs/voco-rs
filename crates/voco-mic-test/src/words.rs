use std::fmt;

/// What happened to one word between the line and what was heard.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    Misheard { said: String, heard: String },
    Missing(String),
    Added(String),
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Misheard { said, heard } => write!(f, "\"{said}\" heard as \"{heard}\""),
            Self::Missing(word) => write!(f, "\"{word}\" missing"),
            Self::Added(word) => write!(f, "\"{word}\" added"),
        }
    }
}

/// A line held against what was heard.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Comparison {
    /// How many words the line has.
    pub said: usize,
    /// The fewest changes that turn the line into what was heard, in order. Their number is the
    /// number of wrong words, and can be larger than `said` when words were added.
    pub changes: Vec<Change>,
}

/// Compares the [`words`] of a line with those that were heard.
///
/// Among equally few changes it takes those that leave the most words heard right. There can be
/// several of those too: for "a b" heard as "b a" either word can be the one that is right.
pub fn compare(said: &str, heard: &str) -> Comparison {
    let (mut said, mut heard) = (words(said), words(heard));
    said.reverse();
    heard.reverse();
    let and = |changes: &[Change], change| [changes, &[change]].concat();

    // best[j]: the changes between the words of the line so far and the first j words heard,
    // both counted from the end.
    let mut best = vec![Vec::new()];
    for word in &heard {
        best.push(and(&best[best.len() - 1], Change::Added(word.clone())));
    }
    for word in &said {
        let before = std::mem::take(&mut best);
        best.push(and(&before[0], Change::Missing(word.clone())));
        for (j, other) in heard.iter().enumerate() {
            let misheard = Change::Misheard {
                said: word.clone(),
                heard: other.clone(),
            };
            let paired = if word == other {
                before[j].clone()
            } else {
                and(&before[j], misheard)
            };
            let missing = and(&before[j + 1], Change::Missing(word.clone()));
            let added = and(&best[j], Change::Added(other.clone()));
            let least = [missing, added].into_iter().fold(paired, |least, other| {
                if cost(&other) < cost(&least) {
                    other
                } else {
                    least
                }
            });
            best.push(least);
        }
    }
    let mut changes = best.pop().unwrap_or_default();
    changes.reverse();
    Comparison {
        said: said.len(),
        changes,
    }
}

fn cost(changes: &[Change]) -> (usize, usize) {
    let misheard = |change: &&Change| matches!(change, Change::Misheard { .. });
    (changes.len(), changes.iter().filter(misheard).count())
}

/// The words of a text in the one form in which they are compared.
///
/// Case, punctuation and the apostrophe of a possessive are dropped, a hyphen separates words,
/// numbers up to 999 become words (`6:30` is "six thirty"), and contractions are written in full
/// ("don't" is "do not").
///
/// It does not look at the meaning. "'s" becomes "is" after the few words where that is likely, so
/// "he's gone" is not the same as "he has gone". "'d" stays as it is, because it is as often "had"
/// as "would". Commas split numbers too: `1,000` is "one zero".
pub fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    let mut words = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '\'') {
        let word = word.trim_matches('\'');
        if let Ok(number @ 0..=999) = word.parse() {
            spell(number, &mut words);
        } else {
            let (stem, rest) = in_full(word);
            words.push(stem.replace('\'', ""));
            words.push(rest.into());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn spell(number: usize, words: &mut Vec<String>) {
    let (name, rest) = match number {
        0..20 => (SMALL[number], 0),
        20..100 => (TENS[number / 10 - 2], number % 10),
        _ => {
            words.push(SMALL[number / 100].into());
            ("hundred", number % 100)
        }
    };
    words.push(name.into());
    if rest > 0 {
        spell(rest, words);
    }
}

/// Splits a contraction into its two words. The second is empty for any other word.
fn in_full(word: &str) -> (&str, &str) {
    const ENDINGS: [(&str, &str); 5] = [
        ("n't", "not"),
        ("'re", "are"),
        ("'ll", "will"),
        ("'ve", "have"),
        ("'m", "am"),
    ];
    const BEFORE_IS: [&str; 10] = [
        "it", "that", "what", "there", "here", "where", "who", "how", "he", "she",
    ];
    match word {
        "can't" | "cannot" => return ("can", "not"),
        "won't" => return ("will", "not"),
        "shan't" => return ("shall", "not"),
        "let's" => return ("let", "us"),
        _ => {}
    }
    for (ending, full) in ENDINGS {
        if let Some(stem) = word.strip_suffix(ending) {
            return (stem, full);
        }
    }
    match word.strip_suffix("'s") {
        Some(stem) if BEFORE_IS.contains(&stem) => (stem, "is"),
        _ => (word, ""),
    }
}
