//! Select All Occurrences: a selection on every whole word equal to a given one, to
//! type over them all at once.

use df_sql::lexer::is_word_continue;

use super::Buffer;

impl Buffer {
    /// Selects every whole-word occurrence of `word`, matching case, comments and
    /// strings included, and returns how many there are. With none, the selections
    /// stay as they were.
    pub fn select_all_occurrences(&mut self, word: &str) -> usize {
        if word.is_empty() {
            return 0;
        }
        let text = &self.text;
        let found: Vec<_> = text
            .match_indices(word)
            .filter(|(start, _)| {
                let before = text[..*start].chars().next_back();
                let after = text[start + word.len()..].chars().next();
                ![before, after].into_iter().flatten().any(is_word_continue)
            })
            .map(|(start, _)| start..start + word.len())
            .collect();
        let count = found.len();
        if count > 0 {
            self.selections = found;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{buffer, marked};

    #[test]
    fn selects_whole_words_everywhere() {
        /// Buffer before, word, buffer after and count.
        type Case<'a> = (&'a str, &'a str, &'a str, usize);
        let cases: &[Case] = &[
            ("|", "as", "|", 0),
            ("a|b", "", "a|b", 0),
            ("a|b", "as", "a|b", 0),
            ("-- as\n'as' as", "as", "-- [as]\n'[as]' [as]", 3),
            (
                "as_ _as as1 as$ añas As (as)",
                "as",
                "as_ _as as1 as$ añas As ([as])",
                1,
            ),
            ("a.b a.bc", "a.b", "[a.b] a.bc", 1),
        ];
        for &(before, word, after, count) in cases {
            let mut buffer = buffer(before);
            assert_eq!(buffer.select_all_occurrences(word), count, "{before:?}");
            assert_eq!(marked(&buffer), after, "{before:?}");
        }
    }
}
