//! A key's value as the rows of a table.

use df_driver_api::RowSet;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::*;

use super::editor::Editor;

#[derive(Default)]
pub(super) struct ValueTable {
    rows: RowSet,
    pub editor: Option<Editor>,
}

impl ValueTable {
    pub fn new(rows: RowSet) -> Self {
        Self { rows, editor: None }
    }

    fn text(&self, row: usize, column: usize) -> &str {
        let cell = self.rows.rows.get(row).and_then(|row| row.get(column));
        cell.and_then(Option::as_deref).unwrap_or_default()
    }
}

impl TableDelegate for ValueTable {
    fn columns_count(&self, _: &App) -> usize {
        self.rows.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let name = self.rows.columns[col_ix].name.clone();
        let width = match name.as_str() {
            "index" => 80.,
            "score" => 120.,
            "id" => 180.,
            "field" => 240.,
            _ => 480.,
        };
        let column = Column::new(name.clone(), name.clone())
            .width(px(width))
            .movable(false);
        match name.as_str() {
            "index" | "score" => column.text_right(),
            _ => column,
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if let Some(editor) = &self.editor
            && editor.is_at(row_ix, col_ix)
        {
            return editor.render(cx);
        }
        let text = self.text(row_ix, col_ix);
        // One line of a value that has several is all a row has room for.
        let line = text.lines().next().unwrap_or_default();
        let shown = match line.len() < text.len() {
            true => format!("{line} …"),
            false => line.to_owned(),
        };
        div()
            .id(SharedString::from(format!("key-cell-{row_ix}-{col_ix}")))
            .test_support()
            .size_full()
            .truncate()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .child(shown)
            .into_any_element()
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        self.text(row_ix, col_ix).to_owned()
    }
}
