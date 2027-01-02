//! Moving through the open table by pages, and reading them again. The grid scrolls
//! without end, so a page is where it stands, not all it shows.

use std::ops::Range;

use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::delegate::{Count, GridDelegate, Source, Status};
use super::go_to_row::Asked;
use super::switch::TableName;
use crate::backend::{Page, TableRows};
use crate::preferences;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoTo {
    First,
    Previous,
    Next,
    Last,
}

/// Where a move ends, while the rows there are not read yet.
#[derive(Debug)]
pub(super) enum Going {
    Row(u64),
    /// The last row, wherever a count says it is.
    End,
    /// The row typed in the prompt, which waits to hear of it.
    Asked(Asked),
}

impl GridDelegate {
    /// The rows of the page the last row on screen is in, counted from zero.
    pub(super) fn page_rows(&self) -> Range<u64> {
        let known = self.known_rows() as u64;
        let size = self.page_size as u64;
        let last = self.visible.end.min(known).saturating_sub(1);
        let start = last - last % size;
        start..(start + size).min(known)
    }

    /// Whether there is anything where `to` leads.
    pub(super) fn can_go(&self, to: GoTo) -> bool {
        let Some((_, more)) = self.table_rows() else {
            return false;
        };
        let page = self.page_rows();
        !self.is_applying()
            && match to {
                GoTo::First | GoTo::Previous => page.start > 0,
                GoTo::Next | GoTo::Last => more || page.end < self.known_rows() as u64,
            }
    }

    fn destination(&self, to: GoTo) -> Going {
        let page = self.page_rows();
        match to {
            GoTo::First => Going::Row(0),
            GoTo::Previous => Going::Row(page.start.saturating_sub(self.page_size as u64)),
            GoTo::Next => Going::Row(page.start + self.page_size as u64),
            GoTo::Last => Going::End,
        }
    }

    /// Whether the rows can be read again now.
    pub(super) fn can_reload(&self) -> bool {
        matches!(self.source, Source::Table(_))
            && !self.is_applying()
            && !self.writing
            && !self.holds_json()
    }

    /// The rows shown, for a request that reads them on its own.
    pub(super) fn table_shown(&self) -> Option<TableRows> {
        let TableName { schema, table, .. } = self.table_name.clone()?;
        let (filter, order) = self.clauses.clone();
        Some(TableRows {
            schema,
            table,
            filter,
            order,
        })
    }

    fn read_again(&mut self, page: Page) {
        // Answers to reads made before are dropped from here on.
        self.generation += 1;
        self.fetching = false;
        self.read_failed = false;
        self.count = Count::Unknown;
        self.going = None;
        self.show_page(page);
    }

    /// Reads the rows again from the first one on screen.
    pub fn reload(&mut self, cx: &mut Context<TableState<Self>>) {
        if !self.can_reload() {
            return;
        }
        self.stop_count();
        let last = (self.known_rows() as u64).saturating_sub(1);
        let first = self.visible.start.min(last);
        let backend = self.backend.clone();
        let answer = async move {
            match backend.goto_row(first + 1).await {
                // The table may have fewer rows by now.
                Err(_) if first > 0 => (0, backend.goto_row(1).await),
                page => (first, page),
            }
        };
        self.replace_rows(answer, |_| {}, cx);
    }

    /// Opens the table again with pages of `size` rows. It would lose pending changes.
    pub fn resize_pages(&mut self, size: usize, cx: &mut Context<TableState<Self>>) {
        let Some(rows) = self.table_shown() else {
            return;
        };
        if !self.can_reload() || self.pending > 0 || self.page_size == size {
            return;
        }
        // A setting changed before is older than this choice.
        self.backend
            .follow_page_size(preferences::get(cx).page_size as usize);
        self.page_size = size;
        let page = self.backend.resize_pages(size, rows);
        self.replace_rows(
            async move { (0, page.await) },
            |delegate| {
                // The core let go of the table to open it again.
                delegate.source = Source::Empty;
                delegate.pending = 0;
            },
            cx,
        );
    }

    /// Shows the rows `answer` brings, scrolled to the row it starts at. When there are
    /// none, `failed` runs and the status says why.
    fn replace_rows(
        &mut self,
        answer: impl Future<Output = (u64, Result<Page, String>)> + 'static,
        failed: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.applying = true;
        self.status = Status::Busy("reading".into());
        cx.notify();
        let generation = self.generation;
        cx.spawn(async move |state, cx| {
            let (first, page) = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if generation != delegate.generation {
                    return;
                }
                delegate.applying = false;
                match page {
                    Ok(page) => {
                        delegate.read_again(page);
                        state.refresh(cx);
                        super::rows::clear_lost_selection(state, cx);
                        reveal(state, first as usize, cx);
                    }
                    Err(err) => {
                        failed(delegate);
                        delegate.status = Status::Error(err);
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }
}

/// Scrolls to `row`, in the view on screen too when it is not the table.
pub(super) fn reveal(
    state: &mut TableState<GridDelegate>,
    row: usize,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    state.delegate_mut().reveal = Some(row);
    state.scroll_to_row(row, cx);
}

/// Moves to another page, reading it first if it was not read yet.
pub(super) fn go(
    state: &mut TableState<GridDelegate>,
    to: GoTo,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate_mut();
    if delegate.can_go(to) {
        delegate.read_failed = false;
        delegate.going = Some(delegate.destination(to));
        go_on(state, cx);
    }
}

/// Goes on with a move that waited for rows or for their count.
pub(super) fn go_on(
    state: &mut TableState<GridDelegate>,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate_mut();
    let Some(going) = delegate.going.take() else {
        return;
    };
    let Some((_, more)) = delegate.table_rows() else {
        return;
    };
    let last = (delegate.known_rows() as u64).saturating_sub(1);
    let row = match &going {
        Going::Asked(asked) if asked.is_cancelled() => return,
        Going::Row(row) | Going::Asked(Asked { row, .. }) if *row <= last => Some(*row),
        // There were fewer rows than the last page read said.
        _ if !more => Some(last),
        Going::Row(row) | Going::Asked(Asked { row, .. }) => {
            delegate.fetch(row + 1, cx);
            None
        }
        Going::End => {
            match delegate.count {
                Count::Total(total) => {
                    // A row and no longer the end, which may have moved since the count.
                    delegate.going = Some(Going::Row(total.saturating_sub(1)));
                    delegate.fetch(total, cx);
                    return;
                }
                Count::Unknown => delegate.count_rows(cx),
                Count::Running => {}
            }
            None
        }
    };
    let Some(row) = row else {
        delegate.going = Some(going);
        return;
    };
    if let Going::Asked(asked) = going {
        asked.arrive(state, row as usize, cx);
    }
    reveal(state, row as usize, cx);
}
