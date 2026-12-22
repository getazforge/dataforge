//! Find among the cells already loaded in the window (GRD-004). Nothing is asked of
//! the server: rows that are not loaded are not searched.

use super::Window;

/// A cell of the window, by 0-based row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPosition {
    pub row: usize,
    pub column: usize,
}

/// The cells that match, and the one the user is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    /// In reading order: row by row, left to right.
    cells: Vec<CellPosition>,
    current: usize,
}

impl Matches {
    pub fn cells(&self) -> &[CellPosition] {
        &self.cells
    }

    /// `None` when nothing matches.
    pub fn current(&self) -> Option<CellPosition> {
        self.cells.get(self.current).copied()
    }

    /// Moves to the next match, and from the last one back to the first.
    pub fn select_next(&mut self) {
        if !self.cells.is_empty() {
            self.current = (self.current + 1) % self.cells.len();
        }
    }
}

/// The cells whose displayed text contains `text`, ignoring case, with the first one
/// current. NULL cells never match, and an empty `text` matches nothing.
pub fn find(window: &Window, text: &str) -> Matches {
    if text.is_empty() {
        return Matches::default();
    }
    let needle = text.to_lowercase();
    let unicode = needs_unicode(&needle);
    let mut cells = Vec::new();
    for (row, values) in window.rows.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            if value
                .as_deref()
                .is_some_and(|v| matches_cell(v, &needle, unicode))
            {
                cells.push(CellPosition { row, column });
            }
        }
    }
    Matches { cells, current: 0 }
}

/// Whether lowercasing a non-ASCII cell could reveal a match that comparing its bytes
/// misses. For an ASCII needle only `İ` and the Kelvin sign can do that, as no other
/// non-ASCII character has ASCII in its lowercase form: `i` and `k`.
fn needs_unicode(needle: &str) -> bool {
    !needle.is_ascii() || needle.contains(['i', 'k'])
}

/// Whether `cell` contains `needle`, which is already lowercase, ignoring case. Only a
/// non-ASCII cell that fails the byte search is ever lowercased: allocating for every
/// cell is too slow for a large window.
fn matches_cell(cell: &str, needle: &str, unicode: bool) -> bool {
    // A byte match ignoring ASCII case is also a match once the cell is lowercased.
    contains_ignoring_ascii_case(cell.as_bytes(), needle.as_bytes())
        // As many characters as bytes means ASCII, which the search above settles.
        // `str::is_ascii` says the same, but is several times slower in a debug build.
        || (unicode && cell.chars().count() != cell.len() && cell.to_lowercase().contains(needle))
}

/// `needle` must be lowercase and not empty. An indexed loop, because iterator adapters
/// are several times slower in a debug build, where the latency limit is also checked.
fn contains_ignoring_ascii_case(cell: &[u8], needle: &[u8]) -> bool {
    if needle.len() > cell.len() {
        return false;
    }
    let (lower, upper) = (needle[0], needle[0].to_ascii_uppercase());
    let last = cell.len() - needle.len();
    let mut start = 0;
    while start <= last {
        if (cell[start] == lower || cell[start] == upper)
            && cell[start..start + needle.len()].eq_ignore_ascii_case(needle)
        {
            return true;
        }
        start += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(rows: &[&[Option<&str>]]) -> Window {
        Window {
            rows: rows
                .iter()
                .map(|row| row.iter().map(|cell| cell.map(str::to_owned)).collect())
                .collect(),
            ..Window::default()
        }
    }

    #[test]
    fn matches_the_displayed_text_of_any_column_ignoring_case() {
        let window = window(&[
            &[Some("1"), Some("Subcategory A"), None],
            &[Some("12"), Some("banana"), Some("SUBCATEGORY")],
            &[None, Some("Ñandú"), Some("")],
        ]);
        /// Searched text and the matching `(row, column)` pairs.
        type Case<'a> = (&'a str, &'a [(usize, usize)]);
        let cases: &[Case] = &[
            ("subcategory", &[(0, 1), (1, 2)]),
            ("sUbCaT", &[(0, 1), (1, 2)]),
            ("1", &[(0, 0), (1, 0)]),
            // Several occurrences in one cell are one match.
            ("an", &[(1, 1), (2, 1)]),
            ("ñANDÚ", &[(2, 1)]),
            ("null", &[]),
            ("", &[]),
            ("missing", &[]),
        ];
        for &(text, expected) in cases {
            let expected: Vec<_> = expected
                .iter()
                .map(|&(row, column)| CellPosition { row, column })
                .collect();
            let matches = find(&window, text);
            assert_eq!(matches.cells(), expected, "{text:?}");
            assert_eq!(matches.current(), expected.first().copied(), "{text:?}");
        }
    }

    #[test]
    fn compares_ascii_and_other_text_ignoring_case() {
        /// Cell, searched text and whether the cell matches.
        type Case<'a> = (&'a str, &'a str, bool);
        let cases: &[Case] = &[
            // Both ASCII.
            ("MiXeD CaSe", "mixed case", true),
            ("mixed case", "D C", true),
            ("ends with Tail", "tAIL", true),
            ("aab", "ab", true),
            ("short", "longer than the cell", false),
            ("abc", "abd", false),
            ("", "a", false),
            // Punctuation that differs from a letter's case by the same bit.
            ("@[", "`{", false),
            // Non-ASCII cell, ASCII text.
            ("Ñandú SUR", "sur", true),
            ("Ñandú", "AND", true),
            ("Ñandú", "nandu", false),
            // `İ` and the Kelvin sign lowercase to ASCII.
            ("\u{130}d", "i", true),
            ("5 \u{212A}", "5 k", true),
            // ASCII cell, non-ASCII text.
            ("Nandu", "ñ", false),
            ("5 k", "\u{212A}", true),
            // Both non-ASCII.
            ("ÑANDÚ", "ñandú", true),
            ("el ñandú", "ÑANDÚ", true),
            ("ñandú", "ñandúes", false),
        ];
        for &(cell, text, expected) in cases {
            let matches = find(&window(&[&[Some(cell)]]), text);
            assert_eq!(!matches.cells().is_empty(), expected, "{cell:?} {text:?}");
        }
    }

    #[test]
    fn only_i_and_k_come_from_lowercasing_other_characters() {
        let ascii: std::collections::BTreeSet<char> = (char::MIN..=char::MAX)
            .filter(|c| !c.is_ascii())
            .flat_map(char::to_lowercase)
            .filter(char::is_ascii)
            .collect();
        assert_eq!(ascii.into_iter().collect::<String>(), "ik");
    }

    #[test]
    fn the_current_match_moves_forward_and_wraps() {
        let window = window(&[&[Some("a"), Some("b")], &[Some("a"), Some("a")]]);
        /// Searched text and the current match before and after each move.
        type Case<'a> = (&'a str, &'a [Option<(usize, usize)>]);
        let cases: &[Case] = &[
            (
                "a",
                &[Some((0, 0)), Some((1, 0)), Some((1, 1)), Some((0, 0))],
            ),
            ("b", &[Some((0, 1)), Some((0, 1))]),
            ("c", &[None, None]),
        ];
        for &(text, visited) in cases {
            let mut matches = find(&window, text);
            for &expected in visited {
                let expected = expected.map(|(row, column)| CellPosition { row, column });
                assert_eq!(matches.current(), expected, "{text:?}");
                matches.select_next();
            }
        }
    }
}
