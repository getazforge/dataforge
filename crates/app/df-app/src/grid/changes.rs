//! Pending changes of the open table: the delegate stages, submits and reverts them
//! through the core, one request at a time.

use df_core::grid::{Staged, Value};
use df_driver_api::Row;
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::delegate::{Count, GridDelegate, Source, Status};
use super::editor::Field;
use super::failed::show_failure;
use super::navigate::reveal;
use super::rows::clear_lost_selection;
use super::switch::{Switch, TableName};
use crate::backend::{CellEdit, Edited, Place, Staging, SubmitFrom, Submitted};

/// A cell of the open table, with its row as the server holds it; a new row has none.
#[derive(Clone, Debug)]
pub struct Cell {
    pub row: Place,
    /// Among the server's columns, wherever it is shown.
    pub column: usize,
    pub shown: Row,
}

/// What waits for the change on its way before it can be asked of the core.
#[derive(Debug)]
pub enum Next {
    /// With another table to show once the changes are kept.
    Submit(Option<TableName>),
    Preview,
    Stage(Staging),
}

impl GridDelegate {
    /// Whether changes would be lost with the table: pending, or on their way.
    pub(super) fn has_unsent_changes(&self) -> bool {
        matches!(self.source, Source::Table(_))
            && (self.pending > 0 || self.writing || self.holds_json())
    }

    /// Whether an array or object is open. Its text would be lost with the rows, so they
    /// stay until it is closed.
    pub(super) fn holds_json(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| matches!(editor.field(), Field::Nested(_)))
    }

    /// The cell of the column shown at `position`, if the open table can take an edit of
    /// it now.
    pub fn editable(&self, row: usize, position: usize) -> Option<Cell> {
        let Source::Table(pages) = &self.source else {
            return None;
        };
        if self.writing || self.is_applying() {
            return None;
        }
        let column = self.layout.source(position)?;
        let row = self.place(row);
        let shown = match row {
            Place::Held(held) if pages.is_deleted(held as u64) => return None,
            Place::Held(held) => pages.row(held as u64)?.clone(),
            Place::New(new) => pages.inserted().get(new).map(|_| Row::new())?,
        };
        Some(Cell { row, column, shown })
    }

    /// The value the cell shows.
    pub fn value_of(&self, cell: &Cell) -> Value {
        let staged = self.staged(cell).map(Staged::value);
        staged
            .or_else(|| cell.shown.get(cell.column))
            .cloned()
            .flatten()
    }

    /// What waits to be submitted for the cell.
    pub(super) fn staged(&self, cell: &Cell) -> Option<&Staged> {
        match (cell.row, &self.source) {
            (Place::Held(row), Source::Table(pages)) => pages.edit(row as u64, cell.column),
            (Place::Held(_), _) => None,
            (Place::New(row), _) => self.new_value(row, cell.column),
        }
    }

    /// Whether the cell would be submitted or read with `value` already.
    pub(super) fn holds_already(&self, cell: &Cell, value: &Staged) -> bool {
        match (self.staged(cell), cell.row) {
            (Some(staged), _) => staged == value,
            (None, Place::New(_)) => *value == Staged::Default,
            (None, Place::Held(_)) => {
                matches!(value, Staged::Value(value) if cell.shown.get(cell.column) == Some(value))
            }
        }
    }

    /// The only values the column accepts, when it has such a list.
    pub fn labels(&self, column: usize) -> Option<&[String]> {
        self.allowed.get(column)?.as_deref()
    }

    /// Stages `value` for the cell, unless it shows it already.
    pub fn edit(&mut self, cell: Cell, value: Value, cx: &mut Context<TableState<Self>>) {
        let value = Staged::Value(value);
        if self.writing || self.holds_already(&cell, &value) {
            return;
        }
        let Some(column) = self.columns.get(cell.column) else {
            return;
        };
        let name = column.name.to_string();
        let row = match cell.row {
            Place::Held(row) => row as u64,
            Place::New(row) => {
                let set = Staging::SetNew {
                    row,
                    column: name,
                    value,
                };
                return self.stage(set, cx);
            }
        };
        let edit = CellEdit {
            row,
            column: name,
            value: value.clone(),
            shown: cell.shown,
        };
        let answer = self.backend.edit_cell(edit);
        let column = cell.column;
        let generation = self.start_write("editing", cx);
        cx.spawn(async move |state, cx| {
            let edited = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                let next = delegate.next.take();
                match edited {
                    Ok(Edited::Staged(pending)) => {
                        if let Source::Table(pages) = &mut delegate.source {
                            pages.set_edit(row, column, value);
                        }
                        delegate.reads += 1;
                        delegate.pending = pending;
                        delegate.status = Status::Idle(String::new());
                        if let Some(next) = next {
                            delegate.run(next, cx);
                        }
                    }
                    Ok(Edited::Moved(page)) => {
                        delegate.hold_page(*page);
                        delegate.status = Status::Error("The row changed on the server".into());
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Does `next`, after the change on its way if there is one.
    pub fn run(&mut self, next: Next, cx: &mut Context<TableState<Self>>) {
        // Still open after a commit: it is broken.
        if self.holds_json() {
            return;
        }
        if self.writing {
            self.next = Some(next);
            return;
        }
        match next {
            Next::Submit(then_show) => self.submit(then_show, cx),
            Next::Preview => self.read_preview(cx),
            Next::Stage(staging) => self.stage(staging, cx),
        }
    }

    /// Sends the pending changes, then asks for `then_show` if the server kept them.
    fn submit(&mut self, then_show: Option<TableName>, cx: &mut Context<TableState<Self>>) {
        if self.is_applying() {
            return;
        }
        if self.pending == 0 {
            self.switch = then_show.map(Switch::Open);
            cx.notify();
            return;
        }
        if self.count == Count::Running {
            self.count = Count::Unknown;
        }
        // New rows may be all there is on screen, and the server has none of them.
        let last_row = self.known_rows().saturating_sub(1) as u64;
        let first_row = self.visible.start.min(last_row);
        let answer = self.backend.submit(SubmitFrom {
            first_row,
            changed: self.changed_rows(),
        });
        self.failed = None;
        let generation = self.start_write("submitting", cx);
        cx.spawn(async move |state, cx| {
            let submitted = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                // Another table may have been asked for while this was on its way.
                let queued = match delegate.next.take() {
                    Some(Next::Submit(then_show)) => then_show,
                    _ => None,
                };
                if matches!(
                    submitted,
                    Ok(Submitted::Reloaded(_) | Submitted::ReloadFailed(_))
                ) {
                    delegate.switch = then_show.or(queued).map(Switch::Open);
                }
                match submitted {
                    Ok(Submitted::Reloaded(page)) => {
                        delegate.reads += 1;
                        delegate.count = Count::Unknown;
                        delegate.show_page(page);
                        state.refresh(cx);
                        reveal(state, first_row as usize, cx);
                    }
                    Ok(Submitted::Partly(page, err)) => {
                        delegate.reads += 1;
                        delegate.count = Count::Unknown;
                        delegate.show_page(page);
                        state.refresh(cx);
                        show_failure(state, err, cx);
                    }
                    Ok(Submitted::Refused(err)) => show_failure(state, err, cx),
                    Ok(Submitted::ReloadFailed(err)) => {
                        delegate.reads += 1;
                        delegate.pending = 0;
                        if let Source::Table(pages) = &mut delegate.source {
                            pages.keep_changes();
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
                            pages.drop_changes();
                        }
                        delegate.status = Status::Idle(String::new());
                        clear_lost_selection(state, cx);
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Marks a request as on its way; its answer is for the returned generation.
    pub(super) fn start_write(&mut self, action: &str, cx: &mut Context<TableState<Self>>) -> u64 {
        self.writing = true;
        self.status = Status::Busy(action.to_owned());
        cx.notify();
        self.opened
    }

    /// Whether the answer is for the table still shown.
    pub(super) fn written(&mut self, generation: u64) -> bool {
        let current = generation == self.opened;
        if current {
            self.writing = false;
        }
        current
    }
}
