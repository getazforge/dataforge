//! Pending changes of the open table: the delegate stages, submits and reverts them
//! through the core, one request at a time.

use df_core::grid::Value;
use df_driver_api::Row;
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::delegate::{Count, GridDelegate, Source, Status};
use crate::backend::{CellEdit, Edited, Submitted};

/// A cell of the open table, with its row as the server holds it.
#[derive(Clone, Debug)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub shown: Row,
}

impl GridDelegate {
    /// The cell, if the open table can take an edit of it now.
    pub fn editable(&self, row: usize, column: usize) -> Option<Cell> {
        let Source::Table(pages) = &self.source else {
            return None;
        };
        if self.writing || self.is_applying() || column >= self.columns.len() {
            return None;
        }
        let shown = pages.row(row as u64)?.clone();
        Some(Cell { row, column, shown })
    }

    /// The value the cell shows.
    pub fn value_of(&self, cell: &Cell) -> Value {
        let edit = match &self.source {
            Source::Table(pages) => pages.edit(cell.row as u64, cell.column),
            _ => None,
        };
        edit.or_else(|| cell.shown.get(cell.column))
            .cloned()
            .flatten()
    }

    /// The only values the column accepts, when it has such a list.
    pub fn labels(&self, column: usize) -> Option<&[String]> {
        self.allowed.get(column)?.as_deref()
    }

    /// Stages `value` for the cell, unless it shows it already.
    pub fn edit(&mut self, cell: Cell, value: Value, cx: &mut Context<TableState<Self>>) {
        if self.writing || self.value_of(&cell) == value {
            return;
        }
        let Some(column) = self.columns.get(cell.column) else {
            return;
        };
        let edit = CellEdit {
            row: cell.row as u64,
            column: column.name.to_string(),
            value: value.clone(),
            shown: cell.shown,
        };
        let answer = self.backend.edit_cell(edit);
        let (row, column) = (cell.row as u64, cell.column);
        let generation = self.start_write("editing", cx);
        cx.spawn(async move |state, cx| {
            let edited = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                let submit = std::mem::take(&mut delegate.submit_next);
                match edited {
                    Ok(Edited::Staged(pending)) => {
                        if let Source::Table(pages) = &mut delegate.source {
                            pages.set_edit(row, column, value);
                        }
                        delegate.reads += 1;
                        delegate.pending = pending;
                        delegate.status = Status::Idle(String::new());
                        if submit {
                            delegate.submit(cx);
                        }
                    }
                    Ok(Edited::Moved(page)) => {
                        delegate.hold_page(page);
                        delegate.status = Status::Error("The row changed on the server".into());
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Sends the pending changes, after the edit on its way if there is one.
    pub fn submit(&mut self, cx: &mut Context<TableState<Self>>) {
        if self.writing {
            self.submit_next = true;
            return;
        }
        if self.pending == 0 || self.is_applying() {
            return;
        }
        if self.count == Count::Running {
            self.count = Count::Unknown;
        }
        let first_row = self.visible.start;
        let answer = self.backend.submit(first_row);
        let generation = self.start_write("submitting", cx);
        cx.spawn(async move |state, cx| {
            let submitted = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                delegate.submit_next = false;
                match submitted {
                    Ok(Submitted::Reloaded(page)) => {
                        delegate.reads += 1;
                        delegate.count = Count::Unknown;
                        delegate.show_page(page);
                        state.refresh(cx);
                        state.scroll_to_row(first_row as usize, cx);
                    }
                    Ok(Submitted::ReloadFailed(err)) => {
                        delegate.reads += 1;
                        delegate.pending = 0;
                        if let Source::Table(pages) = &mut delegate.source {
                            pages.keep_edits();
                        }
                        delegate.status = Status::Error(format!(
                            "Submitted, but reading the rows again failed: {err}"
                        ));
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Drops every pending change.
    pub fn revert(&mut self, cx: &mut Context<TableState<Self>>) {
        if self.writing || self.is_applying() || self.pending == 0 {
            return;
        }
        let answer = self.backend.revert();
        let generation = self.start_write("reverting", cx);
        cx.spawn(async move |state, cx| {
            let reverted = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                match reverted {
                    Ok(()) => {
                        delegate.reads += 1;
                        delegate.pending = 0;
                        if let Source::Table(pages) = &mut delegate.source {
                            pages.drop_edits();
                        }
                        delegate.status = Status::Idle(String::new());
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Marks a request as on its way; its answer is for the returned generation.
    fn start_write(&mut self, action: &str, cx: &mut Context<TableState<Self>>) -> u64 {
        self.writing = true;
        self.status = Status::Busy(action.to_owned());
        cx.notify();
        self.opened
    }

    /// Whether the answer is for the table still shown.
    fn written(&mut self, generation: u64) -> bool {
        let current = generation == self.opened;
        if current {
            self.writing = false;
        }
        current
    }
}
