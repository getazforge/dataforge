//! The user's notes: writing one, and where a new one goes.

use df_core::{Diagram, Position};
use gpui_kit::*;

use super::DiagramPanel;
use super::mouse::cells;
use crate::layouts::prompt::{self, PromptView};

impl DiagramPanel {
    /// Asks for a note, which goes near `at`, a point of the window.
    pub(super) fn add_note(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.layout() else {
            return;
        };
        let near = layout.cell_at(self.pointed(at));
        self.ask_text(("Add note", "Add"), "", window, cx, move |this, text| {
            if let Some(diagram) = this.diagram_mut() {
                let cell = free_cell(diagram, near);
                diagram.add_note(text, cell);
                this.show_last();
            }
        });
    }

    pub(super) fn edit_note(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let note = self
            .diagram()
            .and_then(|diagram| diagram.notes().get(index));
        let Some(text) = note.map(|note| note.text.clone()) else {
            return;
        };
        let words = ("Edit note", "Save");
        self.ask_text(words, &text, window, cx, move |this, text| {
            if let Some(diagram) = this.diagram_mut() {
                diagram.edit_note(index, text);
            }
        });
    }

    fn ask_text(
        &mut self,
        (title, action): (&'static str, &'static str),
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        take: impl Fn(&mut Self, &str) + 'static,
    ) {
        let view = cx.new(|cx| PromptView::name(current, action, window, cx));
        let submitted = prompt::ask(
            title,
            &view,
            window,
            cx,
            move |this: &mut Self, text, cx| {
                let text = text.trim();
                if text.is_empty() {
                    return Err("The note is empty");
                }
                take(this, text);
                cx.notify();
                Ok(())
            },
        );
        self.dialog = Some(submitted);
    }

    /// Brings the last note to the middle of the canvas when it is not whole on it.
    fn show_last(&mut self) {
        let layout = self.layout();
        let Some(note) = layout.and_then(|layout| layout.cards().last().copied()) else {
            return;
        };
        let note = self.camera.bounds_on_canvas(note);
        let canvas = Bounds::new(Point::default(), self.canvas.size);
        if !(canvas.contains(&note.origin) && canvas.contains(&note.bottom_right())) {
            self.pan(canvas.center() - note.center());
        }
    }
}

/// The nearest cell with nothing in it, along the row or the column of `near`.
pub(super) fn free_cell(diagram: &Diagram, near: Position) -> Position {
    let taken = cells(diagram);
    // One of this many cells is free.
    let around = |at: usize| at.saturating_sub(taken.len())..=at + taken.len();
    let along_row = around(near.column).map(|column| Position { column, ..near });
    let along_column = around(near.row).map(|row| Position { row, ..near });
    let away = |cell: &Position| cell.column.abs_diff(near.column) + cell.row.abs_diff(near.row);
    let cells = along_row.chain(along_column);
    let free = cells.filter(|cell| !taken.contains(cell));
    free.min_by_key(away).unwrap_or(near)
}
