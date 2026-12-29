//! The rows as the CSV text a copy or an export writes, to read and select. An open
//! table shows the page the toolbar names; a result, all it holds.

use std::ops::Range;

use df_core::Format;
use df_core::export::{ExportOptions, to_text};
use df_driver_api::{Column, Row};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::table::TableDelegate;
use gpui_kit::*;

use super::Grid;
use crate::grid::GridPanel;
use crate::grid::delegate::{GridDelegate, Source};
use crate::grid::look::in_cell_font;
use crate::grid::range::Area;

pub(in crate::grid) struct TextView {
    state: Entity<EditorState>,
    transposed: bool,
    /// The rows, the columns and the state of their values the text is of.
    of: Option<(Range<usize>, Vec<usize>, [u64; 3])>,
}

impl TextView {
    pub fn new(transposed: bool, window: &mut Window, cx: &mut Context<GridPanel>) -> Self {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .folding(false)
                .soft_wrap(false)
        });
        Self {
            state,
            transposed,
            of: None,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }

    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    /// Writes the rows again if they are others, going first to the page of the row `to`.
    pub fn follow(
        &mut self,
        grid: &Grid,
        to: Option<usize>,
        window: &mut Window,
        cx: &mut Context<GridPanel>,
    ) {
        if let Some(row) = to {
            grid.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                let first = row - row % delegate.page_size.max(1);
                let page = first..first + delegate.page_size;
                delegate.visible_rows_changed(page, window, cx);
            });
        }
        let delegate = grid.read(cx).delegate();
        let area = Area {
            rows: delegate.rows_as_text(),
            columns: 0..delegate.layout.shown().len(),
        };
        let of = (
            area.rows.clone(),
            delegate.layout.shown().to_vec(),
            delegate.versions(),
        );
        if self.of.as_ref() == Some(&of) {
            return;
        }
        self.of = Some(of);
        // Empty while a row of the page is still being read.
        let text = delegate.part(&area).map(|(columns, rows)| {
            let (columns, rows, header) = match self.transposed {
                true => (Vec::new(), on_side(columns, &rows), false),
                false => (columns, rows, true),
            };
            let format = Format::Csv;
            to_text(&columns, &rows, ExportOptions { format, header })
        });
        self.state.update(cx, |state, cx| {
            state.set_value(text.unwrap_or_default(), window, cx);
        });
    }

    pub fn render(&self, cx: &App) -> AnyElement {
        let editor = Editor::new(&self.state)
            .readonly(true)
            .bordered(false)
            .aria_label("Rows")
            .size_full();
        in_cell_font(div(), cx)
            .size_full()
            .child(editor)
            .into_any_element()
    }
}

/// A row for each column: its name and its values.
fn on_side(columns: Vec<Column>, rows: &[Row]) -> Vec<Row> {
    let columns = columns.into_iter().enumerate();
    columns
        .map(|(ix, column)| {
            let values = rows.iter().map(|row| row.get(ix).cloned().flatten());
            std::iter::once(Some(column.name)).chain(values).collect()
        })
        .collect()
}

impl GridDelegate {
    /// The rows of the page, with the new ones if it is the last; all of a result's.
    fn rows_as_text(&self) -> Range<usize> {
        if !matches!(self.source, Source::Table(_)) {
            return 0..self.row_count();
        }
        let page = self.page_rows();
        let (start, end) = (page.start as usize, page.end as usize);
        if end == self.known_rows() {
            start..self.row_count()
        } else {
            start..end
        }
    }
}
