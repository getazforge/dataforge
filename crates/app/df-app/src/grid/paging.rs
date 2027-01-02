//! Reading the pages of an open table as the user scrolls.

use df_core::workspace::ColumnLayout;
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::*;

use super::column::columns;
use super::delegate::{GridDelegate, Source, Status};
use super::navigate::{Going, go_on};
use crate::backend::Page;

impl GridDelegate {
    /// Adds a page read while scrolling to the rows held.
    pub(super) fn hold_page(&mut self, page: Page) {
        let widened = self.schema != page.window.columns;
        let laid_out = widened.then(|| self.layout.saved(&self.names()));
        if let Source::Table(pages) = &mut self.source {
            if widened {
                // A page of documents brought fields, or a type, that the held rows were
                // read without: they are read again as they come on screen.
                self.columns = columns(&page.window.columns, page.window.rows.iter(), &self.look);
                self.schema.clone_from(&page.window.columns);
                self.allowed.clone_from(&page.allowed);
                pages.forget_windows();
            }
            pages.set_changes(&page);
            pages.insert(page.window, self.visible.clone());
            self.pending = page.pending;
            self.pages_held += 1;
        }
        if let Some(laid_out) = laid_out {
            self.layout = ColumnLayout::of(&laid_out, &self.names());
        }
    }

    /// Reads the page holding the first visible row that is not held.
    pub(super) fn fetch_missing(&mut self, cx: &mut Context<TableState<Self>>) {
        if let Source::Table(pages) = &self.source
            && let Some(row) = pages.missing(self.visible.clone())
        {
            self.fetch(row, cx);
        }
    }

    /// Moves the core's window to the 1-based `row`; one read at a time.
    pub(super) fn fetch(&mut self, row: u64, cx: &mut Context<TableState<Self>>) {
        // The core would read the page under the new filter.
        if self.fetching || self.applying {
            return;
        }
        self.fetching = true;
        let answer = self.backend.goto_row(row);
        let sent = (self.generation, self.reads);
        cx.spawn(async move |state, cx| {
            let page = answer.await;
            state.update(cx, |state, cx| {
                let read = state.delegate().known_rows();
                let columns = state.delegate().schema.len();
                state.delegate_mut().fetched(sent, page, cx);
                if state.delegate().schema.len() != columns {
                    state.refresh(cx);
                }
                follow_new_rows(state, read, cx);
                go_on(state, cx);
            })
        })
        .detach();
    }

    fn fetched(
        &mut self,
        (generation, reads): (u64, u64),
        page: Result<Page, String>,
        cx: &mut Context<TableState<Self>>,
    ) {
        if generation != self.generation {
            return;
        }
        self.fetching = false;
        match page {
            Ok(page) => {
                if reads == self.reads {
                    self.hold_page(page);
                }
                // The user may have scrolled past this page while it was read.
                self.fetch_missing(cx);
            }
            Err(err) => match self.going.take() {
                // The prompt says why, and the rows held are read on from as before.
                Some(Going::Asked(asked)) => asked.refuse(err),
                _ => {
                    self.read_failed = true;
                    self.status = Status::Error(err);
                }
            },
        }
        cx.notify();
    }
}

/// Keeps a selected new row selected when a page read before it moves it down.
fn follow_new_rows(
    state: &mut TableState<GridDelegate>,
    read: usize,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let added = state.delegate().known_rows().saturating_sub(read);
    if added == 0 {
        return;
    }
    match state.selection() {
        TableSelection::Cell(row, column) if row >= read => {
            state.set_selected_cell(row + added, column, cx);
        }
        TableSelection::Row(row) if row >= read => state.set_selected_row(row + added, cx),
        _ => {}
    }
}
