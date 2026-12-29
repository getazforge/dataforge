//! Whole rows of the open table: new ones after the rows read, deletions, reverting
//! the selected change and reading the statements a submit would send.

use df_core::grid::Value;
use gpui_kit::component::table::{TableDelegate, TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::changes::Next;
use super::delegate::{GridDelegate, Source, Status};
use super::editor::{Then, focus_cells};
use super::navigate::reveal;
use crate::backend::{Changed, Original, RowAt, Staging};

/// Shown for a column of a new row that nothing was typed into.
pub(super) const DEFAULT: &str = "DEFAULT";

/// Which row a row of the grid is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// One the server holds, by its position in the table's current order.
    Held(usize),
    /// One waiting to be inserted, numbered in the order they were added.
    New(usize),
}

/// The selected row of the grid, and the position its column is shown at when one of its
/// cells is selected.
pub(super) fn selected(selection: TableSelection) -> Option<(usize, Option<usize>)> {
    match selection {
        TableSelection::Cell(row, column) => Some((row, Some(column))),
        TableSelection::Row(row) => Some((row, None)),
        TableSelection::Column(_) | TableSelection::None => None,
    }
}

impl GridDelegate {
    /// Rows of the open table read so far; new rows come after them.
    pub(super) fn known_rows(&self) -> usize {
        match &self.source {
            Source::Table(pages) => pages.known_rows() as usize,
            _ => 0,
        }
    }

    /// Every row of the grid, those waiting to be inserted too.
    pub(super) fn row_count(&self) -> usize {
        match &self.source {
            Source::Empty => 0,
            Source::Table(pages) => pages.known_rows() as usize + pages.inserted().len(),
            Source::Result(rows) => rows.len(),
        }
    }

    pub(super) fn place(&self, row: usize) -> Place {
        match &self.source {
            Source::Table(pages) if row >= self.known_rows() && !pages.inserted().is_empty() => {
                Place::New(row - self.known_rows())
            }
            _ => Place::Held(row),
        }
    }

    pub(super) fn is_deleted(&self, row: usize) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.is_deleted(row as u64))
    }

    /// What was typed into a column of a new row, if anything.
    pub(super) fn new_value(&self, row: usize, column: usize) -> Option<&Value> {
        let Source::Table(pages) = &self.source else {
            return None;
        };
        let name = &self.columns.get(column)?.name;
        let values = pages.inserted().get(row)?;
        let typed = values.iter().find(|(column, _)| column == name.as_ref());
        typed.map(|(_, value)| value)
    }

    /// A row the server holds, while its page is in memory.
    fn row_at(&self, row: usize) -> Option<RowAt> {
        let Source::Table(pages) = &self.source else {
            return None;
        };
        let shown = pages.row(row as u64)?.clone();
        Some(RowAt {
            row: row as u64,
            shown,
        })
    }

    /// The deletion of the selected row, unless it waits for one already. Deleting a
    /// new row just drops it.
    pub(super) fn deletion(&self, selection: TableSelection) -> Option<Staging> {
        let (row, _) = selected(selection)?;
        match self.place(row) {
            Place::New(new) => Some(Staging::DropNew(new)),
            Place::Held(held) if self.is_deleted(held) => None,
            Place::Held(held) => self.row_at(held).map(Staging::Delete),
        }
    }

    /// A new row holding what the selected one holds.
    pub(super) fn cloning(&self, selection: TableSelection) -> Option<Staging> {
        let (row, _) = selected(selection)?;
        let original = match self.place(row) {
            Place::New(new) => Original::New(new),
            Place::Held(held) => Original::Held(self.row_at(held)?),
        };
        Some(Staging::Clone(original))
    }

    /// The revert of the selected row's change, or of the selected cell's.
    pub(super) fn reversion(&self, selection: TableSelection) -> Option<Staging> {
        let (row, position) = selected(selection)?;
        match self.place(row) {
            Place::New(new) => Some(Staging::DropNew(new)),
            Place::Held(held) => {
                let column = position.and_then(|position| self.layout.source(position));
                // A deletion is of the whole row, whichever cell is selected.
                let column = column
                    .filter(|_| !self.is_deleted(held))
                    .and_then(|column| Some(self.columns.get(column)?.name.to_string()));
                let at = self.row_at(held)?;
                Some(Staging::Revert { at, column })
            }
        }
    }

    /// Whether the selection has a pending change of its own.
    pub(super) fn can_revert(&self, selection: TableSelection) -> bool {
        let (Some((row, position)), Source::Table(pages)) = (selected(selection), &self.source)
        else {
            return false;
        };
        let column = position.and_then(|position| self.layout.source(position));
        match self.place(row) {
            Place::New(_) => true,
            Place::Held(row) => {
                let edited = |column| pages.edit(row as u64, column).is_some();
                self.is_deleted(row)
                    || column.map_or_else(|| (0..self.columns.len()).any(edited), edited)
            }
        }
    }

    pub(super) fn stage(&mut self, staging: Staging, cx: &mut Context<TableState<Self>>) {
        if self.is_applying() {
            return;
        }
        let adds = matches!(staging, Staging::AddRow | Staging::Clone(_));
        let action = match staging {
            Staging::AddRow => "adding a row",
            Staging::Clone(_) => "cloning a row",
            Staging::Delete(_) => "deleting",
            Staging::Revert { .. } | Staging::DropNew(_) => "reverting",
            Staging::SetNew { .. } => "editing",
        };
        let answer = self.backend.stage(staging);
        let generation = self.start_write(action, cx);
        cx.spawn(async move |state, cx| {
            let changed = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                let next = delegate.next.take();
                match changed {
                    Ok(Changed::Done(page)) => {
                        delegate.reads += 1;
                        delegate.hold_page(page);
                        delegate.status = Status::Idle(String::new());
                        if adds {
                            select_last_row(state, cx);
                        } else {
                            clear_lost_selection(state, cx);
                        }
                        if let Some(next) = next {
                            state.delegate_mut().run(next, cx);
                        }
                    }
                    Ok(Changed::Moved(page)) => {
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

    pub(super) fn read_preview(&mut self, cx: &mut Context<TableState<Self>>) {
        if self.pending == 0 || self.is_applying() {
            return;
        }
        let answer = self.backend.preview();
        let generation = self.start_write("previewing", cx);
        cx.spawn(async move |state, cx| {
            let statements = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                delegate.next = None;
                match statements {
                    Ok(statements) => {
                        delegate.preview = Some(statements);
                        delegate.status = Status::Idle(String::new());
                    }
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

/// Selects the row just added, for its values to be typed.
fn select_last_row(
    state: &mut TableState<GridDelegate>,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let Some(row) = state.delegate().rows_count(cx).checked_sub(1) else {
        return;
    };
    state.set_selected_cell(row, 0, cx);
    reveal(state, row, cx);
}

/// Drops a selection of a row that is no longer there.
pub(super) fn clear_lost_selection(
    state: &mut TableState<GridDelegate>,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let rows = state.delegate().rows_count(cx);
    if selected(state.selection()).is_some_and(|(row, _)| row >= rows) {
        state.clear_selection(cx);
    }
}

impl GridPanel {
    pub(super) fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            focus_cells(state, window, cx);
            state.delegate_mut().run(Next::Stage(Staging::AddRow), cx);
        });
    }

    pub(super) fn clone_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            if let Some(clone) = state.delegate().cloning(state.selection()) {
                state.delegate_mut().run(Next::Stage(clone), cx);
            }
        });
    }

    pub(super) fn delete_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            if let Some(deletion) = state.delegate().deletion(state.selection()) {
                state.delegate_mut().run(Next::Stage(deletion), cx);
            }
        });
    }

    pub(super) fn revert_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            if let Some(reversion) = state.delegate().reversion(state.selection()) {
                state.delegate_mut().run(Next::Stage(reversion), cx);
            }
        });
    }
}
