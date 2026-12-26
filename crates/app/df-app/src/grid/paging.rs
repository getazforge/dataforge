//! Reading the pages of an open table as the user scrolls.

use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::delegate::{GridDelegate, Source, Status};
use crate::backend::Page;

impl GridDelegate {
    /// Adds a page read while scrolling to the rows held.
    pub(super) fn hold_page(&mut self, page: Page) {
        if let Source::Table(pages) = &mut self.source {
            let (first, len) = (page.window.first_row, page.window.rows.len());
            pages.insert(page.window, self.visible.clone());
            pages.set_edits(first, len, page.edits);
            self.pending = page.pending;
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
            state.update(cx, |state, cx| state.delegate_mut().fetched(sent, page, cx))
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
            Err(err) => {
                self.read_failed = true;
                self.status = Status::Error(err);
            }
        }
        cx.notify();
    }
}
