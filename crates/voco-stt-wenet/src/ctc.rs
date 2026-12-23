use std::ops::Range;

use voco_core::Error;

use crate::tokens::{BLANK, Tokens};

/// Builds a transcript from the best token of each model output frame (greedy CTC decoding).
///
/// A token that repeats in consecutive frames counts once; with a blank in between it counts
/// twice. The text only ever grows.
#[derive(Debug, Default)]
pub(crate) struct Decoder {
    text: String,
    previous: usize,
    frames: u64,
    heard: Range<u64>,
}

impl Decoder {
    /// Adds the next frame, whose best token is `id`.
    pub(crate) fn push(&mut self, id: usize, tokens: &Tokens) -> Result<(), Error> {
        let piece = tokens
            .get(id)
            .ok_or_else(|| Error::Backend(format!("the model gave the unknown token {id}")))?;
        if id != BLANK {
            if self.heard.is_empty() {
                self.heard.start = self.frames;
            }
            self.heard.end = self.frames + 1;
            if id != self.previous {
                self.append(piece);
            }
        }
        self.previous = id;
        self.frames += 1;
        Ok(())
    }

    fn append(&mut self, piece: &str) {
        let at_gap = self.text.is_empty() || self.text.ends_with(' ');
        self.text.push_str(match piece.strip_prefix(' ') {
            Some(rest) if at_gap => rest,
            _ => piece,
        });
    }

    /// The transcript so far.
    pub(crate) fn text(&self) -> &str {
        self.text.trim_end()
    }

    /// Bytes of [`text`](Self::text) up to the end of the last word that cannot grow any more.
    pub(crate) fn stable_len(&self) -> usize {
        self.text.rfind(' ').unwrap_or(0)
    }

    /// The frames from the first token to the last, empty if there was none.
    pub(crate) fn heard(&self) -> Range<u64> {
        self.heard.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "<blank> 0\n<unk> 1\n▁ 2\n▁STUFF 3\nED 4\n' 5\n▁É 6\nL 7\n";

    fn tokens() -> Tokens {
        Tokens::parse(TABLE).expect("table")
    }

    fn decode(ids: &[usize]) -> Decoder {
        let mut decoder = Decoder::default();
        for &id in ids {
            decoder.push(id, &tokens()).expect("a known token");
        }
        decoder
    }

    #[test]
    fn repeats_merge_unless_a_blank_separates_them() {
        for (ids, text) in [
            (&[7][..], "l"),
            (&[7, 7, 7], "l"),
            (&[7, 0, 7], "ll"),
            (&[7, 7, 0, 0, 7, 7], "ll"),
            (&[0, 7, 4, 7, 0], "ledl"),
        ] {
            assert_eq!(decode(ids).text(), text, "{ids:?}");
        }
    }

    #[test]
    fn words_are_split_by_one_space() {
        for (ids, text) in [
            (&[3, 0, 3][..], "stuff stuff"),
            (&[2, 3, 2, 3], "stuff stuff"),
            (&[3, 2, 7], "stuff l"),
            (&[7, 2], "l"),
            (&[1, 3, 1, 4], "stuffed"),
            (&[2], ""),
            (&[], ""),
        ] {
            assert_eq!(decode(ids).text(), text, "{ids:?}");
        }
    }

    #[test]
    fn a_word_is_stable_once_the_next_one_begins() {
        for (ids, stable) in [
            (&[][..], ""),
            (&[3], ""),
            (&[3, 4], ""),
            (&[3, 2], "stuff"),
            (&[3, 2, 7], "stuff"),
            (&[6, 7, 6], "él"),
        ] {
            let decoder = decode(ids);
            assert_eq!(
                decoder.text().get(..decoder.stable_len()),
                Some(stable),
                "{ids:?}"
            );
        }
    }

    #[test]
    fn stable_text_never_changes() {
        let tokens = tokens();
        let mut decoder = Decoder::default();
        let mut state = 1_u32;
        let mut stable = String::new();
        for _ in 0..5_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let id = (state >> 16) as usize % tokens.len();
            decoder.push(id, &tokens).expect("a known token");
            let now = decoder.text().get(..decoder.stable_len());
            let now = now.expect("a char boundary").to_owned();
            assert!(now.starts_with(&stable), "{stable:?} became {now:?}");
            stable = now;
        }
        assert!(stable.len() > 5_000);
    }

    #[test]
    fn heard_runs_from_the_first_token_to_the_last() {
        for (ids, heard) in [
            (&[][..], 0..0),
            (&[0, 0], 0..0),
            (&[7], 0..1),
            (&[0, 7, 7, 0], 1..3),
            (&[0, 0, 3, 0, 0, 4, 0], 2..6),
        ] {
            assert_eq!(decode(ids).heard(), heard, "{ids:?}");
        }
    }

    #[test]
    fn a_token_outside_the_table_is_an_error() {
        assert!(Decoder::default().push(7, &tokens()).is_ok());
        assert!(Decoder::default().push(8, &tokens()).is_err());
    }
}
