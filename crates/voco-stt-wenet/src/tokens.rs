use voco_core::Error;

/// Id of the token for "no new token in this frame".
pub(crate) const BLANK: usize = 0;
const SPECIAL: [&str; 3] = ["<blank>", "<unk>", "<sos/eos>"];

/// The text each token id adds, in lower case and with a space where a word begins.
#[derive(Debug)]
pub(crate) struct Tokens(Vec<String>);

impl Tokens {
    /// Reads `tokens.txt`: one `piece id` per line, with the ids counting up from the blank.
    pub(crate) fn parse(table: &str) -> Result<Self, Error> {
        let pieces: Option<Vec<_>> = table
            .lines()
            .enumerate()
            .map(|(id, line)| {
                let (piece, number) = line.split_once(' ')?;
                let blank = piece == SPECIAL[BLANK];
                (number.parse() == Ok(id) && blank == (id == BLANK)).then(|| text(piece))
            })
            .collect();
        match pieces {
            Some(pieces) if !pieces.is_empty() => Ok(Self(pieces)),
            _ => Err(Error::Backend("the token table is malformed".into())),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn get(&self, id: usize) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }
}

fn text(piece: &str) -> String {
    if SPECIAL.contains(&piece) {
        String::new()
    } else {
        piece.replace('▁', " ").to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_lower_case_with_a_space_where_a_word_begins() {
        let table = "<blank> 0\n<unk> 1\n' 2\n▁ 3\n▁HELLO 4\nLO 5\n<sos/eos> 6\n";
        let tokens = Tokens::parse(table).expect("table");
        assert_eq!(tokens.len(), 7);
        let texts: Vec<_> = (0..8).map(|id| tokens.get(id)).collect();
        let want = ["", "", "'", " ", " hello", "lo", ""];
        assert_eq!(texts[..7], want.map(Some));
        assert_eq!(texts[7], None);
    }

    #[test]
    fn a_malformed_table_is_an_error() {
        for table in [
            "",
            "\n",
            "A 0\n",
            "<blank> 1\n",
            "<blank> 0\nA\n",
            "<blank> 0\nA B\n",
            "<blank> 0\nA 2\n",
            "<blank> 0\nA 1 1\n",
            "<blank> 0\n<blank> 1\n",
            "<blank> 0\n\nA 2\n",
        ] {
            assert!(Tokens::parse(table).is_err(), "{table:?}");
        }
    }
}
