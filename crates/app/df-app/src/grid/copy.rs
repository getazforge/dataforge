//! Copying the selection to the clipboard: the copy chord, and a row's copy menu.
//! What a column copies is in `column_copy`.

use df_core::Format;
use df_core::export::{ExportOptions, to_insert, to_markdown, to_text};
use df_driver_api::Row;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{TableDelegate, TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::column_copy::lines;
use super::delegate::{GridDelegate, Source};

actions!(grid, [CopySelection]);

/// What a copied row is written as.
#[derive(Clone, Copy)]
enum CopyAs {
    /// As a file export writes it.
    File(Format),
    Markdown,
    SqlInsert,
}

const ROW_FORMATS: [(&str, CopyAs); 5] = [
    ("Copy (TSV)", CopyAs::File(Format::Tsv)),
    ("Copy as CSV", CopyAs::File(Format::Csv)),
    ("Copy as JSON", CopyAs::File(Format::Json)),
    ("Copy as Markdown", CopyAs::Markdown),
    ("Copy as SQL INSERT", CopyAs::SqlInsert),
];

impl GridPanel {
    pub(super) fn copy_selection(
        &mut self,
        _: &CopySelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = self.table.read(cx);
        if let Some(text) = table
            .delegate()
            .copied(table.selection(), CopyAs::File(Format::Tsv))
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}

impl GridDelegate {
    /// The selection as clipboard text: a cell's value alone, a row as `kind`, or a
    /// column's values one per line.
    fn copied(&self, selection: TableSelection, kind: CopyAs) -> Option<String> {
        match selection {
            TableSelection::Cell(row, column) => Some(
                self.shown_row(row)?
                    .get(column)?
                    .clone()
                    .unwrap_or_default(),
            ),
            TableSelection::Row(row) => Some(self.row_text(&[self.shown_row(row)?], kind)),
            TableSelection::Column(column) => self.column_values(column).map(|v| lines(&v)),
            TableSelection::None => None,
        }
    }

    fn row_text(&self, rows: &[Row], kind: CopyAs) -> String {
        match kind {
            CopyAs::File(format) => {
                let options = ExportOptions {
                    format,
                    header: true,
                };
                to_text(&self.schema, rows, options)
            }
            CopyAs::Markdown => to_markdown(&self.schema, rows),
            CopyAs::SqlInsert => {
                let table = self.table_name.as_ref();
                let table = table.map(|(schema, name)| (schema.as_str(), name.as_str()));
                to_insert(self.engine, table, &self.schema, rows)
            }
        }
    }

    /// The row's values as the grid shows them, pending changes included; `None`
    /// while its page is not held.
    pub(super) fn shown_row(&self, row: usize) -> Option<Row> {
        match &self.source {
            Source::Empty => None,
            Source::Table(pages) => {
                let mut values = pages.row(row as u64)?.clone();
                for (column, value) in values.iter_mut().enumerate() {
                    if let Some(edit) = pages.edit(row as u64, column) {
                        value.clone_from(edit);
                    }
                }
                Some(values)
            }
            Source::Result(rows) => rows.get(row).cloned(),
        }
    }
}

pub(super) fn row_menu(
    row: usize,
    menu: PopupMenu,
    cx: &mut Context<TableState<GridDelegate>>,
) -> PopupMenu {
    ROW_FORMATS.into_iter().fold(menu, |menu, (label, kind)| {
        let table = cx.weak_entity();
        menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
            // The table is gone only with its window.
            let _ = table.update(cx, |state, cx| {
                let text = state.delegate().copied(TableSelection::Row(row), kind);
                if let Some(text) = text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            });
        }))
    })
}

/// Opens the row's menu from a cell too: the table keeps a right-click on a cell to
/// itself, so its own row menu never hears it.
pub(super) fn with_row_menu(
    row: usize,
    column: usize,
    cell: AnyElement,
    cx: &mut Context<TableState<GridDelegate>>,
) -> impl IntoElement + use<> {
    let table = cx.weak_entity();
    div()
        .id(SharedString::from(format!("cell-{row}-{column}")))
        .test_support()
        .size_full()
        .child(cell)
        .context_menu(move |menu, window, cx| {
            let Some(table) = table.upgrade() else {
                return menu;
            };
            table.update(cx, |state, cx| {
                // Outlines the row the menu is about.
                state.set_right_clicked_row(Some(row), cx);
                state.delegate_mut().context_menu(row, menu, window, cx)
            })
        })
}
