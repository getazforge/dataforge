//! The text operations of the SQL editor, on a buffer with one or more carets or
//! selections (EDT-015). The view that draws it is not part of the core.

mod case;
mod find;
mod lines;
mod occurrences;
#[cfg(test)]
mod testing;

use std::ops::Range;

pub use find::Matches;

/// The text being edited and where the user is in it.
#[derive(Clone, Debug)]
pub struct Buffer {
    text: String,
    /// Byte ranges on character boundaries, in text order, never empty as a list and
    /// never overlapping. An empty range is a caret.
    selections: Vec<Range<usize>>,
}

impl Buffer {
    /// A buffer with the caret at the start.
    pub fn new(text: impl Into<String>) -> Self {
        let mut buffer = Self {
            text: text.into(),
            selections: Vec::new(),
        };
        buffer.put_caret(0);
        buffer
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selections(&self) -> &[Range<usize>] {
        &self.selections
    }

    /// The caret of the first selection, which sits at its end.
    pub fn caret(&self) -> usize {
        self.selections[0].end
    }

    /// The line of the caret, counted from 1.
    pub fn caret_line(&self) -> usize {
        self.text[..self.caret()].matches('\n').count() + 1
    }

    /// Replaces every selection with `range`. Refuses one that is reversed, outside
    /// the text or inside a character.
    #[must_use]
    pub fn select(&mut self, range: Range<usize>) -> bool {
        let valid = self.text.get(range.clone()).is_some();
        if valid {
            self.selections.clear();
            self.selections.push(range);
        }
        valid
    }

    /// Selects every one of `ranges`, for an editor with several cursors. Refuses an
    /// empty list, ranges out of order or overlapping, and any that `select` would.
    #[must_use]
    pub fn select_each(&mut self, ranges: Vec<Range<usize>>) -> bool {
        let valid = !ranges.is_empty()
            && ranges
                .iter()
                .all(|range| self.text.get(range.clone()).is_some())
            && ranges.windows(2).all(|pair| pair[0].end <= pair[1].start);
        if valid {
            self.selections = ranges;
        }
        valid
    }

    /// Puts a single caret at the start of `line`, counted from 1. Refuses a line the
    /// text does not have.
    #[must_use]
    pub fn move_to_line(&mut self, line: usize) -> bool {
        let start = line.checked_sub(1).and_then(|index| {
            std::iter::once(0)
                .chain(self.text.match_indices('\n').map(|(at, _)| at + 1))
                .nth(index)
        });
        start.is_some_and(|start| self.select(start..start))
    }

    fn put_caret(&mut self, offset: usize) {
        self.selections.clear();
        self.selections.push(offset..offset);
    }

    /// Types `text` over every selection, leaving a caret after each copy.
    pub fn type_text(&mut self, text: &str) {
        let edits = self
            .selections
            .iter()
            .map(|selection| (selection.clone(), text.to_owned()))
            .collect();
        let typed = self.apply(edits);
        self.selections = typed
            .into_iter()
            .map(|range| range.end..range.end)
            .collect();
    }

    /// Replaces each range with its text, moving the selections along, and returns
    /// where each new text ended up. `edits` are in text order and do not overlap.
    fn apply(&mut self, edits: Vec<(Range<usize>, String)>) -> Vec<Range<usize>> {
        for selection in &mut self.selections {
            *selection = shifted(selection.start, &edits)..shifted(selection.end, &edits);
        }
        let mut result = String::with_capacity(self.text.len());
        let mut inserted = Vec::with_capacity(edits.len());
        let mut copied = 0;
        for (range, text) in edits {
            result.push_str(&self.text[copied..range.start]);
            inserted.push(result.len()..result.len() + text.len());
            result.push_str(&text);
            copied = range.end;
        }
        result.push_str(&self.text[copied..]);
        self.text = result;
        inserted
    }
}

/// Where `offset` lands after `edits`: an insertion at the offset pushes it forward,
/// and an offset inside replaced text goes to the end of the replacement.
fn shifted(offset: usize, edits: &[(Range<usize>, String)]) -> usize {
    let (mut added, mut removed) = (0, 0);
    for (range, text) in edits {
        if offset < range.start || (offset == range.start && !range.is_empty()) {
            break;
        }
        if offset < range.end {
            return range.start + added - removed + text.len();
        }
        added += text.len();
        removed += range.len();
    }
    offset + added - removed
}

#[cfg(test)]
mod tests {
    use super::testing::{buffer, marked};
    use super::*;

    #[test]
    fn moves_the_caret_to_a_line() {
        /// Text, line and the buffer afterwards; `None` when the line does not exist.
        type Case<'a> = (&'a str, usize, Option<&'a str>);
        let cases: &[Case] = &[
            ("", 1, Some("|")),
            ("a\nb", 2, Some("a\n|b")),
            ("a\n", 2, Some("a\n|")),
            ("a\nb", 3, None),
            ("a", 0, None),
        ];
        for &(text, line, expected) in cases {
            let mut buffer = Buffer::new(text);
            let moved = buffer.move_to_line(line);
            assert_eq!(moved, expected.is_some(), "{text:?} {line}");
            if let Some(expected) = expected {
                assert_eq!(marked(&buffer), expected);
                assert_eq!(buffer.caret_line(), line);
            }
        }
    }

    #[test]
    fn refuses_a_selection_outside_the_text_or_inside_a_character() {
        let mut buffer = Buffer::new("ñ");
        for range in [0..1, 1..2, 0..3, Range { start: 2, end: 0 }] {
            assert!(!buffer.select(range.clone()), "{range:?}");
        }
        assert!(buffer.select(0..2));
    }

    #[test]
    fn selects_several_ranges_in_text_order() {
        let mut buffer = Buffer::new("abñ");
        // None at all, inside a character, out of order and overlapping.
        let refused: [&[(usize, usize)]; 4] =
            [&[], &[(2, 3)], &[(1, 2), (0, 1)], &[(0, 2), (1, 4)]];
        for pairs in refused {
            let ranges: Vec<_> = pairs.iter().map(|&(start, end)| start..end).collect();
            assert!(!buffer.select_each(ranges.clone()), "{ranges:?}");
        }
        assert!(buffer.select_each(vec![0..1, 1..1, 2..4]));
        assert_eq!(buffer.selections(), [0..1, 1..1, 2..4]);
    }

    #[test]
    fn typing_replaces_each_selection() {
        /// Buffer before, typed text and buffer after.
        type Case<'a> = (&'a str, &'a str, &'a str);
        let cases: &[Case] = &[
            ("|", "a", "a|"),
            ("a|b", "xy", "axy|b"),
            ("[one\ntwo] three", "1", "1| three"),
            ("[a] [a][a]", "bb", "bb| bb|bb|"),
            ("x[ñ]y", "", "x|y"),
        ];
        for &(before, text, after) in cases {
            let mut buffer = buffer(before);
            buffer.type_text(text);
            assert_eq!(marked(&buffer), after, "{before:?}");
        }
    }
}
