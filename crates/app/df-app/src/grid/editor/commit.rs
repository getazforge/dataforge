//! Closing the editor: what it holds is staged or dropped, and the focus goes on.

use df_core::grid::documents::cell_text;
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::{Editor, Field, SetNull, Surface, Then, focus_cells};
use crate::backend::Place;
use crate::grid::GridPanel;
use crate::grid::changes::Cell;
use crate::grid::delegate::{GridDelegate, Status};
use crate::grid::navigate::reveal;

impl GridPanel {
    /// Stages what the open editor holds, if it changes the cell, and closes it. Broken JSON
    /// stays open to be mended, and holds back what would close it.
    pub fn commit_editor(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let nested = match self.nested_value(cx) {
            Ok(nested) => nested,
            Err(error) => {
                self.show_status(Status::Error(error), cx);
                return;
            }
        };
        let Some(editor) = self.take_editor(cx) else {
            return;
        };
        let value = match &editor.field {
            Field::Nested(_) => nested,
            Field::Text(input) => editor.typed.then(|| input.read(cx).value().to_string()),
            Field::Labels(state, labels, _) => {
                let selected = state.read(cx).selected_index();
                selected.and_then(|index| labels.get(index.row).cloned())
            }
        };
        self.leave_editor(&editor, then, window, cx);
        let in_record = editor.surface == Surface::Record;
        if let Some(value) = value {
            self.stage(editor.cell, Some(value), cx);
        }
        // Tab goes through the record as through any form.
        if in_record && then == Then::Next {
            self.edit_field(window, cx);
        }
    }

    /// What an open editor of an array or object holds, as the cell shows it.
    fn nested_value(&self, cx: &App) -> Result<Option<String>, String> {
        let delegate = self.table.read(cx).delegate();
        let Some(editor) = &delegate.editor else {
            return Ok(None);
        };
        let (Field::Nested(input), Some(column)) =
            (&editor.field, delegate.schema.get(editor.cell.column))
        else {
            return Ok(None);
        };
        cell_text(&input.read(cx).value(), &column.type_name)
            .map(Some)
            .map_err(|_| "This is not valid JSON".to_owned())
    }

    pub(super) fn commit_label(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.take_editor(cx) else {
            return;
        };
        self.leave_editor(&editor, Then::Grid, window, cx);
        if let Field::Labels(_, labels, _) = &editor.field
            && let Some(label) = labels.get(row)
        {
            self.stage(editor.cell, Some(label.clone()), cx);
        }
    }

    pub(super) fn cancel_editor(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.take_editor(cx) {
            self.leave_editor(&editor, then, window, cx);
        }
    }

    fn take_editor(&mut self, cx: &mut Context<Self>) -> Option<Editor> {
        self.table.update(cx, |state, cx| {
            cx.notify();
            state.delegate_mut().editor.take()
        })
    }

    fn leave_editor(
        &mut self,
        editor: &Editor,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if then == Then::Stay {
            return;
        }
        match &self.record {
            Some(record) if editor.surface == Surface::Record => record.focus(window, cx),
            _ => self
                .table
                .update(cx, |state, cx| focus_cells(state, window, cx)),
        }
        if then == Then::Next {
            self.table
                .update(cx, |state, cx| select_after(state, &editor.cell, cx));
        }
    }

    fn stage(&mut self, cell: Cell, value: Option<String>, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().edit(cell, value, cx);
        });
    }

    /// Sets the cell being edited, or the selected one, to NULL.
    pub fn set_null(&mut self, _: &SetNull, window: &mut Window, cx: &mut Context<Self>) {
        let cell = match self.take_editor(cx) {
            Some(editor) => {
                self.leave_editor(&editor, Then::Grid, window, cx);
                Some(editor.cell)
            }
            None => self.editable(self.surface(window), cx),
        };
        if let Some(cell) = cell {
            self.stage(cell, None, cx);
        }
    }
}

/// Selects the cell after `cell`, going on to the next row after the last column.
fn select_after(
    state: &mut TableState<GridDelegate>,
    cell: &Cell,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    use gpui_kit::component::table::TableDelegate;

    let columns = state.delegate().columns_count(cx);
    let Some(position) = state.delegate().layout.position(cell.column) else {
        return;
    };
    let rows = state.delegate().rows_count(cx);
    let current = match cell.row {
        Place::Held(row) => row,
        Place::New(row) => state.delegate().known_rows() + row,
    };
    let (row, column) = if position + 1 < columns {
        (current, position + 1)
    } else if current + 1 < rows {
        (current + 1, 0)
    } else {
        (current, position)
    };
    state.set_selected_cell(row, column, cx);
    state.scroll_to_col(column, cx);
    if row != current {
        reveal(state, row, cx);
    }
}
