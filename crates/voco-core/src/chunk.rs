use std::time::Duration;

use crate::types::{TextRange, TtsInput};

const DEFAULT_ABBREVIATIONS: [&str; 20] = [
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "mt", "vs", "cf", "approx", "dept", "gen",
    "col", "capt", "sgt", "lt", "rev", "fig",
];

const CASELESS_SENTENCE_ENDS: [char; 6] = [
    '\u{061D}', '\u{061E}', '\u{061F}', '\u{06D4}', '\u{0964}', '\u{0965}',
];
const WIDE_SENTENCE_ENDS: [char; 3] = ['。', '！', '？'];
const WIDE_CLAUSE_ENDS: [char; 5] = ['—', '，', '、', '；', '：'];
const CLOSERS: [char; 19] = [
    ')', ']', '}', '"', '\'', '”', '’', '»', '」', '』', '）', '》', '】', '〉', '〕', '］', '｝',
    '*', '_',
];

/// Where a [`TextChunker`] may cut. Lengths are in `char`s.
///
/// The defaults are a first clause of 5 characters, later clauses of 60, phrases of at most 200, an idle limit of 500 ms and a short list of English abbreviations. Build one by chaining the `with_*` methods on [`Default`]; read values back with the getters of the same name without the prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkerConfig {
    first_clause_chars: usize,
    clause_chars: usize,
    max_chars: usize,
    max_idle: Duration,
    abbreviations: Vec<String>,
}

impl Default for ChunkerConfig {
    fn default() -> Self {
        Self {
            first_clause_chars: 5,
            clause_chars: 60,
            max_chars: 200,
            max_idle: Duration::from_millis(500),
            abbreviations: DEFAULT_ABBREVIATIONS.map(String::from).to_vec(),
        }
    }
}

impl ChunkerConfig {
    /// Sets the length from which a clause end cuts the first phrase of a reply, and of the text after a flush. Default 5.
    pub fn with_first_clause_chars(mut self, chars: usize) -> Self {
        self.first_clause_chars = chars;
        self
    }

    /// Sets the length from which a clause end cuts any later phrase. Default 60.
    pub fn with_clause_chars(mut self, chars: usize) -> Self {
        self.clause_chars = chars;
        self
    }

    /// Sets the longest phrase. Zero is taken as one. Default 200.
    ///
    /// White space that would fill a phrase on its own is not counted: it goes with the text after it.
    pub fn with_max_chars(mut self, chars: usize) -> Self {
        self.max_chars = chars.max(1);
        self
    }

    /// Sets how long the text may stall before [`TextChunker::tick`] emits it. [`Duration::MAX`] turns this off. Default 500 ms.
    pub fn with_max_idle(mut self, max_idle: Duration) -> Self {
        self.max_idle = max_idle;
        self
    }

    /// Replaces the words after which a full stop does not end a sentence. Case and a final full stop are ignored.
    pub fn with_abbreviations<I, S>(mut self, abbreviations: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.abbreviations = abbreviations
            .into_iter()
            .map(|word| word.as_ref().trim_end_matches('.').to_lowercase())
            .collect();
        self
    }

    /// The clause length for a first phrase.
    pub fn first_clause_chars(&self) -> usize {
        self.first_clause_chars
    }

    /// The clause length for a later phrase.
    pub fn clause_chars(&self) -> usize {
        self.clause_chars
    }

    /// The longest phrase.
    pub fn max_chars(&self) -> usize {
        self.max_chars
    }

    /// The stall after which text is emitted.
    pub fn max_idle(&self) -> Duration {
        self.max_idle
    }

    /// The abbreviations, lower-cased and without their final full stop.
    pub fn abbreviations(&self) -> &[String] {
        &self.abbreviations
    }
}

/// One piece of text to synthesise in a single request.
///
/// It converts into one [`TtsInput::Text`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Phrase {
    /// The text, with the white space that preceded it.
    pub text: String,
    /// Where `text` lies in the text pushed since the chunker was created or cleared, as [`TtsOutput::Audio`](crate::TtsOutput::Audio) reports it.
    pub range: TextRange,
}

impl From<Phrase> for TtsInput {
    fn from(phrase: Phrase) -> Self {
        TtsInput::Text { delta: phrase.text }
    }
}

/// Splits streamed reply text into phrases for a text-to-speech engine that takes whole phrases.
///
/// A phrase ends at a sentence end, at a line break, at a long enough clause, at [`ChunkerConfig::max_chars`], when the text stalls, or at [`TextChunker::flush`]. No phrase is only white space. The phrases joined are exactly the text pushed, less any white space still waiting for text to follow it. Without ticks they do not depend on how that text was cut into deltas.
///
/// The chunker reads no clock: times are passed in, measured from any fixed origin.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
/// use voco_core::TextChunker;
///
/// let mut chunker = TextChunker::default();
/// let phrases = chunker.push(Duration::ZERO, "Sure. Dr. Lee is in");
/// assert_eq!(phrases[0].text, "Sure.");
/// assert_eq!(chunker.flush().map(|p| p.range), Some(5..19));
/// ```
#[derive(Clone, Debug, Default)]
pub struct TextChunker {
    config: ChunkerConfig,
    pending: String,
    pending_chars: usize,
    blank_chars: usize,
    offset: usize,
    spoke: bool,
    mid_line: bool,
    pushed_at: Duration,
}

impl TextChunker {
    /// Creates an empty chunker.
    pub fn new(config: ChunkerConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// The settings in use.
    pub fn config(&self) -> &ChunkerConfig {
        &self.config
    }

    /// Appends a delta received at `at` and returns the phrases it completes.
    pub fn push(&mut self, at: Duration, delta: &str) -> Vec<Phrase> {
        let mut phrases = Vec::new();
        if !delta.is_empty() {
            self.pushed_at = at;
        }
        for c in delta.chars() {
            if let Some(end) = self.boundary_before(c) {
                phrases.push(self.take(end));
            }
            if c.is_whitespace() && self.blank_chars == self.pending_chars {
                self.blank_chars += 1;
            }
            self.pending.push(c);
            self.pending_chars += 1;
            while self.pending_chars > self.limit() {
                let end = self.forced_cut();
                phrases.push(self.take(end));
            }
        }
        phrases
    }

    /// The time from which [`TextChunker::tick`] will emit the waiting text, if there is any to emit.
    pub fn deadline(&self) -> Option<Duration> {
        if self.config.max_idle == Duration::MAX || self.pending.trim().is_empty() {
            return None;
        }
        self.pushed_at.checked_add(self.config.max_idle)
    }

    /// Emits the waiting text if nothing has been pushed for [`ChunkerConfig::max_idle`] or longer at `now`.
    pub fn tick(&mut self, now: Duration) -> Option<Phrase> {
        let due = self.deadline().is_some_and(|deadline| now >= deadline);
        due.then(|| self.take(self.pending.len()))
    }

    /// Emits all waiting text, at the end of a reply or before a pause such as a tool call. White space alone is not emitted; it waits to lead the next phrase.
    ///
    /// The text that follows starts afresh: its first phrase may be short again, and a number at its start may be a list marker. Ranges go on from here.
    pub fn flush(&mut self) -> Option<Phrase> {
        let phrase = (!self.pending.trim().is_empty()).then(|| self.take(self.pending.len()));
        self.spoke = false;
        self.mid_line = false;
        phrase
    }

    /// Drops the waiting text and restarts the ranges at 0, ready for the next reply.
    pub fn clear(&mut self) {
        self.pending.clear();
        self.pending_chars = 0;
        self.blank_chars = 0;
        self.offset = 0;
        self.spoke = false;
        self.mid_line = false;
    }

    fn take(&mut self, end: usize) -> Phrase {
        let rest = self.pending.split_off(end);
        let text = std::mem::replace(&mut self.pending, rest);
        self.pending_chars -= text.chars().count();
        self.blank_chars = self
            .pending
            .chars()
            .take_while(|c| c.is_whitespace())
            .count();
        let last_line = text.rsplit('\n').next();
        self.mid_line = last_line.is_some_and(|line| !line.trim().is_empty());
        let range = self.offset..self.offset + text.len();
        self.offset = range.end;
        self.spoke = true;
        Phrase { text, range }
    }

    /// The length of the phrase that `next` shows to be complete.
    fn boundary_before(&self, next: char) -> Option<usize> {
        if next.is_whitespace() {
            return None;
        }
        let head = self.pending.trim_end();
        if head.is_empty() {
            return None;
        }
        let gap = &self.pending[head.len()..];
        if gap.contains('\n') {
            return Some(head.len());
        }
        let core = head.trim_end_matches(CLOSERS);
        let mark = core.chars().next_back()?;
        let attached = gap.is_empty();
        if attached && (CLOSERS.contains(&next) || WIDE_SENTENCE_ENDS.contains(&next)) {
            return None;
        }
        let ends = match mark {
            _ if WIDE_SENTENCE_ENDS.contains(&mark) => true,
            '.' | '!' | '?' | '…' => {
                !attached && !next.is_lowercase() && !(mark == '.' && self.dot_continues(core))
            }
            _ if CASELESS_SENTENCE_ENDS.contains(&mark) => !attached,
            _ => {
                let after = gap.chars().next().unwrap_or(next);
                self.ends_clause(mark, after) && self.long_enough(head)
            }
        };
        ends.then_some(head.len())
    }

    fn ends_clause(&self, mark: char, next: char) -> bool {
        match mark {
            '—' => next != '—',
            ',' | ';' | ':' => next.is_whitespace(),
            _ => WIDE_CLAUSE_ENDS.contains(&mark),
        }
    }

    fn long_enough(&self, head: &str) -> bool {
        let needed = if self.spoke {
            self.config.clause_chars
        } else {
            self.config.first_clause_chars
        };
        head.chars().count() >= needed
    }

    /// Whether the full stop ending `core` belongs to an abbreviation, an initial or a list number.
    fn dot_continues(&self, core: &str) -> bool {
        let stem = &core[..core.len() - 1];
        let before = stem.trim_end_matches(|c: char| c.is_alphanumeric() || c == '.');
        let word = &stem[before.len()..];
        let mut letters = word.chars();
        let initial = matches!(
            (letters.next(), letters.next()),
            (Some(c), None) if c.is_uppercase() && c != 'I'
        );
        let dotted = word.contains('.')
            && word.split('.').all(|part| {
                let mut letters = part.chars();
                letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none()
            });
        let list_number = (1..=3).contains(&word.len())
            && word.bytes().all(|b| b.is_ascii_digit())
            && before.trim().is_empty()
            && (before.contains('\n') || !self.mid_line);
        initial || dotted || list_number || self.config.abbreviations.contains(&word.to_lowercase())
    }

    /// The longest the waiting text may grow before it is cut.
    fn limit(&self) -> usize {
        let max = self.config.max_chars;
        if self.blank_chars < max {
            max
        } else {
            self.blank_chars + max
        }
    }

    /// Where to cut text over the limit: after its last clause, else its last word, else its last character that fits.
    fn forced_cut(&self) -> usize {
        let limit = self.limit();
        let mut clause = None;
        let mut word = None;
        let mut hard = self.pending.len();
        let mut previous = None;
        for (chars, (at, next)) in self.pending.char_indices().enumerate() {
            if chars > limit {
                break;
            }
            if let Some(mark) = previous.filter(|c: &char| !c.is_whitespace()) {
                if self.ends_clause(mark, next) {
                    clause = Some(at);
                }
                if next.is_whitespace() {
                    word = Some(at);
                }
            }
            if chars == limit {
                hard = at;
            }
            previous = Some(next);
        }
        clause.or(word).unwrap_or(hard)
    }
}
