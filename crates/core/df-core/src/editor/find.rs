//! Find and Replace All. Both ignore case.

use std::ops::Range;

use super::Buffer;

/// What Find highlights.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    /// In text order, without overlaps.
    pub ranges: Vec<Range<usize>>,
    /// The index in `ranges` of the match the user is on: the first one from the caret
    /// on, wrapping to the top. `None` when nothing matches.
    pub current: Option<usize>,
}

impl Buffer {
    pub fn find(&self, query: &str) -> Matches {
        let ranges = occurrences(self.text(), query);
        let from = self.selections[0].start;
        let current = (!ranges.is_empty()).then(|| {
            ranges
                .iter()
                .position(|range| range.start >= from)
                .unwrap_or(0)
        });
        Matches { ranges, current }
    }

    /// Replaces every match of `query` and returns how many there were.
    pub fn replace_all(&mut self, query: &str, replacement: &str) -> usize {
        let edits = occurrences(self.text(), query)
            .into_iter()
            .map(|range| (range, replacement.to_owned()))
            .collect();
        self.apply(edits).len()
    }
}

/// Ranges of `text`, not of a lower-cased copy, whose lengths could differ.
fn occurrences(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let mut found = Vec::new();
    if needle.is_empty() {
        return found;
    }
    let mut next = 0;
    for (start, _) in text.char_indices() {
        if start < next {
            continue;
        }
        if let Some(len) = match_length(&text[start..], &needle) {
            next = start + len;
            found.push(start..next);
        }
    }
    found
}

/// The bytes at the start of `text` that spell the lower-case `needle`.
fn match_length(text: &str, needle: &[char]) -> Option<usize> {
    let mut expected = needle.iter().copied();
    for (at, c) in text.char_indices() {
        for lower in c.to_lowercase() {
            if expected.next() != Some(lower) {
                return None;
            }
        }
        if expected.len() == 0 {
            return Some(at + c.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::testing::{buffer, marked};

    #[test]
    fn finds_matches_and_the_current_one() {
        /// Buffer, query, matched texts and current index.
        type Case<'a> = (&'a str, &'a str, &'a [&'a str], Option<usize>);
        let cases: &[Case] = &[
            ("", "a", &[], None),
            ("abc", "", &[], None),
            ("abc", "abcd", &[], None),
            ("Select SELECT", "select", &["Select", "SELECT"], Some(0)),
            ("a |a a", "a", &["a", "a", "a"], Some(1)),
            ("a a|", "a", &["a", "a"], Some(0)),
            // Matches do not overlap.
            ("aaaaa", "aa", &["aa", "aa"], Some(0)),
            ("one\ntwo", "E\nT", &["e\nt"], Some(0)),
            ("el ÑANDÚ", "ñandú", &["ÑANDÚ"], Some(0)),
            // The Kelvin sign is longer than the `k` it lowercases to.
            ("5 \u{212A}m", "km", &["\u{212A}m"], Some(0)),
        ];
        for &(text, query, expected, current) in cases {
            let buffer = buffer(text);
            let matches = buffer.find(query);
            let found: Vec<_> = matches
                .ranges
                .iter()
                .map(|range| &buffer.text()[range.clone()])
                .collect();
            assert_eq!(found, expected, "{text:?} {query:?}");
            assert_eq!(matches.current, current, "{text:?} {query:?}");
        }
    }

    #[test]
    fn replaces_every_match_and_keeps_the_caret_in_place() {
        /// Buffer before, query, replacement, buffer after and replaced count.
        type Case<'a> = (&'a str, &'a str, &'a str, &'a str, usize);
        let cases: &[Case] = &[
            ("|", "a", "b", "|", 0),
            ("abc|", "", "x", "abc|", 0),
            ("as C, as c|", "as c", "as z", "as z, as z|", 2),
            ("aa aa |end", "aa", "b", "b b |end", 2),
            ("x a|bc y", "abc", "de", "x de| y", 1),
            ("|a a", "a", "aa", "|aa aa", 2),
            ("[a\nb a]", "a", "", "[\nb ]", 2),
        ];
        for &(before, query, replacement, after, count) in cases {
            let mut buffer = buffer(before);
            assert_eq!(buffer.replace_all(query, replacement), count, "{before:?}");
            assert_eq!(marked(&buffer), after, "{before:?}");
        }
    }
}
