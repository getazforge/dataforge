//! Copying the selection to the clipboard: the copy chord, and a row's "Copy as" menu.

use df_core::Format;
use df_core::export::{ExportOptions, to_text};
use df_driver_api::Row;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{TableDelegate, TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::delegate::{GridDelegate, Source};

actions!(grid, [CopySelection]);

const ROW_FORMATS: [(&str, Format); 3] = [
    ("Copy (TSV)", Format::Tsv),
    ("Copy as CSV", Format::Csv),
    ("Copy as JSON", Format::Json),
];

impl GridPanel {
    pub(super) fn copy_selection(
        &mut self,
        _: &CopySelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = self.table.read(cx);
        if let Some(text) = table.delegate().copied(table.selection(), Format::Tsv) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}

impl GridDelegate {
    /// The selection as clipboard text: a cell's value alone, or a row in `format`.
    fn copied(&self, selection: TableSelection, format: Format) -> Option<String> {
        match selection {
            TableSelection::Cell(row, column) => Some(
                self.shown_row(row)?
                    .get(column)?
                    .clone()
                    .unwrap_or_default(),
            ),
            TableSelection::Row(row) => {
                let options = ExportOptions {
                    format,
                    header: true,
                };
                Some(to_text(&self.schema, &[self.shown_row(row)?], options))
            }
            TableSelection::Column(_) | TableSelection::None => None,
        }
    }

    /// The row's values as the grid shows them, pending changes included; `None`
    /// while its page is not held.
    fn shown_row(&self, row: usize) -> Option<Row> {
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
    ROW_FORMATS.into_iter().fold(menu, |menu, (label, format)| {
        let table = cx.weak_entity();
        menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
            // The table is gone only with its window.
            let _ = table.update(cx, |state, cx| {
                let text = state.delegate().copied(TableSelection::Row(row), format);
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
