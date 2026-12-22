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
    let mut cells = Vec::new();
    for (row, values) in window.rows.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            if value
                .as_deref()
                .is_some_and(|v| v.to_lowercase().contains(&needle))
            {
                cells.push(CellPosition { row, column });
            }
        }
    }
    Matches { cells, current: 0 }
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
