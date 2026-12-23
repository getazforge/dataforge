//! The rows of an open table that the UI holds: a few windows read through
//! `TableGrid`, the ones furthest from the visible rows dropped first, so memory stays
//! bounded however far the user scrolls.

use std::collections::BTreeMap;
use std::ops::Range;

use df_core::grid::{Value, Window};
use df_driver_api::Row;

/// Windows kept at once; a window holds one page of `PAGE_SIZE` rows.
const MAX_WINDOWS: usize = 6;

#[derive(Debug)]
pub struct Pages {
    page_size: u64,
    /// Windows by the 0-based table row they start at.
    windows: BTreeMap<u64, Vec<Row>>,
    /// Rows known to exist: the end of the furthest window read.
    known: u64,
    /// Rows exist after `known`.
    more: bool,
    /// Values waiting to be submitted, by table row and column. The windows keep
    /// what the server holds.
    edits: BTreeMap<(u64, usize), Value>,
}

impl Pages {
    pub fn new(first: Window, page_size: usize) -> Self {
        let mut pages = Self {
            page_size: page_size.max(1) as u64,
            windows: BTreeMap::new(),
            known: 0,
            more: false,
            edits: BTreeMap::new(),
        };
        pages.insert(first, 0..0);
        pages
    }

    pub fn known_rows(&self) -> u64 {
        self.known
    }

    pub fn has_more(&self) -> bool {
        self.more
    }

    pub fn held_rows(&self) -> usize {
        self.windows.values().map(Vec::len).sum()
    }

    /// The row's cells, or `None` while its window is not held.
    pub fn row(&self, row: u64) -> Option<&Row> {
        let (start, rows) = self.windows.range(..=row).next_back()?;
        rows.get((row - start) as usize)
    }

    /// The pending value of a cell.
    pub fn edit(&self, row: u64, column: usize) -> Option<&Value> {
        self.edits.get(&(row, column))
    }

    /// The cell's value as shown: the pending one, or the server's; `None` while its
    /// window is not held.
    pub fn value(&self, row: u64, column: usize) -> Option<&Value> {
        self.edit(row, column)
            .or_else(|| self.row(row)?.get(column))
    }

    pub fn set_edit(&mut self, row: u64, column: usize, value: Value) {
        self.edits.insert((row, column), value);
    }

    /// Replaces the pending values of the `len` rows from `first` with `edits`, given
    /// by row within them.
    pub fn set_edits(&mut self, first: u64, len: usize, edits: Vec<(usize, usize, Value)>) {
        let end = first + len as u64;
        self.edits.retain(|(row, _), _| !(first..end).contains(row));
        for (row, column, value) in edits {
            self.set_edit(first + row as u64, column, value);
        }
    }

    pub fn drop_edits(&mut self) {
        self.edits.clear();
    }

    /// Takes the pending values as the server's, once it has kept them.
    pub fn keep_edits(&mut self) {
        for ((row, column), value) in std::mem::take(&mut self.edits) {
            let held = self.windows.range_mut(..=row).next_back();
            let cell = held
                .and_then(|(start, rows)| rows.get_mut((row - start) as usize)?.get_mut(column));
            if let Some(cell) = cell {
                *cell = value;
            }
        }
    }

    /// Adds a window read from the server, then drops the windows furthest from
    /// `visible` beyond the limit.
    pub fn insert(&mut self, window: Window, visible: Range<u64>) {
        let end = window.first_row + window.rows.len() as u64;
        if end >= self.known {
            self.known = end;
            self.more = window.has_more;
        }
        self.windows.insert(window.first_row, window.rows);
        while self.windows.len() > MAX_WINDOWS {
            let Some(furthest) = self.furthest_from(&visible) else {
                break;
            };
            self.windows.remove(&furthest);
        }
    }

    /// The 1-based row to move the table's window to so that `visible` is covered,
    /// or `None` when every visible row is held.
    pub fn missing(&self, visible: Range<u64>) -> Option<u64> {
        let row = visible
            .clone()
            .find(|&row| row < self.known && self.row(row).is_none())?;
        Some(row - row % self.page_size + 1)
    }

    /// The 1-based row where the next unread page starts.
    pub fn next_page(&self) -> Option<u64> {
        self.more.then_some(self.known + 1)
    }

    fn furthest_from(&self, visible: &Range<u64>) -> Option<u64> {
        let distance = |start: u64, len: usize| {
            let end = start + len as u64;
            if end <= visible.start {
                visible.start - end
            } else {
                start.saturating_sub(visible.end)
            }
        };
        self.windows
            .iter()
            .max_by_key(|(start, rows)| distance(**start, rows.len()))
            .map(|(start, _)| *start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(first_row: u64, len: u64, has_more: bool) -> Window {
        Window {
            columns: Vec::new(),
            rows: (first_row..first_row + len)
                .map(|ix| vec![Some(ix.to_string())])
                .collect(),
            first_row,
            has_more,
        }
    }

    fn cell(pages: &Pages, row: u64) -> Option<String> {
        pages.row(row).and_then(|r| r[0].clone())
    }

    #[test]
    fn grows_page_by_page_until_the_end() {
        let mut pages = Pages::new(window(0, 10, true), 10);
        assert_eq!(pages.next_page(), Some(11));
        pages.insert(window(10, 4, false), 0..10);
        assert_eq!(pages.known_rows(), 14);
        assert_eq!(pages.next_page(), None);
        assert_eq!(cell(&pages, 13).as_deref(), Some("13"));
    }

    #[test]
    fn keeps_a_bounded_number_of_windows_near_the_visible_rows() {
        let mut pages = Pages::new(window(0, 10, true), 10);
        for page in 1..20 {
            pages.insert(window(page * 10, 10, true), page * 10..page * 10 + 5);
        }
        assert_eq!(pages.held_rows(), MAX_WINDOWS * 10);
        assert_eq!(cell(&pages, 0), None);
        assert_eq!(cell(&pages, 195).as_deref(), Some("195"));
        assert_eq!(pages.missing(0..5), Some(1));
        assert_eq!(pages.missing(195..199), None);
    }

    #[test]
    fn a_short_last_window_may_start_off_the_page_grid() {
        let mut pages = Pages::new(window(0, 10, true), 10);
        pages.insert(window(15, 10, false), 15..20);
        assert_eq!(pages.known_rows(), 25);
        assert_eq!(pages.missing(10..20), Some(11));
        assert_eq!(cell(&pages, 24).as_deref(), Some("24"));
    }
}
