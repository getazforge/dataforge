//! The rows of an open table that the UI holds: a few windows read through
//! `TableGrid`, the ones furthest from the visible rows dropped first, so memory stays
//! bounded however far the user scrolls.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use df_core::grid::{Staged, Window};
use df_driver_api::Row;

use crate::backend::{NewRow, Page};

/// Windows kept at once; a window holds one page of rows.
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
    edits: BTreeMap<(u64, usize), Staged>,
    /// Table rows waiting to be deleted.
    deleted: BTreeSet<u64>,
    /// Rows waiting to be inserted; the grid shows them after the rows read.
    inserted: Vec<NewRow>,
}

impl Pages {
    pub fn new(first: Window, page_size: usize) -> Self {
        let mut pages = Self {
            page_size: page_size.max(1) as u64,
            windows: BTreeMap::new(),
            known: 0,
            more: false,
            edits: BTreeMap::new(),
            deleted: BTreeSet::new(),
            inserted: Vec::new(),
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

    #[cfg(test)]
    pub fn held_rows(&self) -> usize {
        self.windows.values().map(Vec::len).sum()
    }

    /// The row's cells, or `None` while its window is not held.
    pub fn row(&self, row: u64) -> Option<&Row> {
        let (start, rows) = self.windows.range(..=row).next_back()?;
        rows.get((row - start) as usize)
    }

    /// The pending value of a cell.
    pub fn edit(&self, row: u64, column: usize) -> Option<&Staged> {
        self.edits.get(&(row, column))
    }

    pub fn set_edit(&mut self, row: u64, column: usize, value: Staged) {
        self.edits.insert((row, column), value);
    }

    pub fn is_deleted(&self, row: u64) -> bool {
        self.deleted.contains(&row)
    }

    /// The rows with a pending change, in order.
    pub fn changed(&self) -> Vec<u64> {
        let edited = self.edits.keys().map(|(row, _)| *row);
        let rows: BTreeSet<u64> = edited.chain(self.deleted.iter().copied()).collect();
        rows.into_iter().collect()
    }

    pub fn inserted(&self) -> &[NewRow] {
        &self.inserted
    }

    /// Takes what `page` says is pending: in its window's rows, and the new rows.
    pub fn set_changes(&mut self, page: &Page) {
        let first = page.window.first_row;
        let range = first..first + page.window.rows.len() as u64;
        self.edits.retain(|(row, _), _| !range.contains(row));
        self.deleted.retain(|row| !range.contains(row));
        for (row, column, value) in &page.edits {
            self.set_edit(first + *row as u64, *column, value.clone());
        }
        self.deleted
            .extend(page.deleted.iter().map(|&row| first + row as u64));
        self.inserted.clone_from(&page.inserted);
    }

    pub fn drop_changes(&mut self) {
        self.edits.clear();
        self.deleted.clear();
        self.inserted.clear();
    }

    /// Takes the pending values as the server's, once it has kept them. Where the new
    /// and deleted rows now are is not known until the rows are read again, nor is what a
    /// default or an expression became: the window of such a cell is dropped.
    pub fn keep_changes(&mut self) {
        for ((row, column), value) in std::mem::take(&mut self.edits) {
            let Some((&start, rows)) = self.windows.range_mut(..=row).next_back() else {
                continue;
            };
            let held = rows.get_mut((row - start) as usize);
            let Some(cell) = held.and_then(|row| row.get_mut(column)) else {
                continue;
            };
            match value {
                Staged::Value(value) => *cell = value,
                Staged::Default | Staged::Expression(_) => {
                    self.windows.remove(&start);
                }
            }
        }
        self.drop_changes();
    }

    /// Drops the rows held, but not what is known of the table or what is pending.
    pub fn forget_windows(&mut self) {
        self.windows.clear();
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
    fn kept_changes_hold_only_the_values_that_are_known() {
        let mut pages = Pages::new(window(0, 10, true), 10);
        pages.insert(window(10, 10, false), 0..10);
        pages.set_edit(1, 0, Some("x".to_owned()).into());
        pages.set_edit(12, 0, Staged::Expression("now()".into()));
        pages.keep_changes();
        assert_eq!(cell(&pages, 1).as_deref(), Some("x"));
        assert_eq!(pages.missing(0..20), Some(11));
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
