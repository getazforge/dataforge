//! Copying the selection to the clipboard: the copy chord, and a row's copy menu.
//! What a column copies is in `column_copy`.

use df_core::Format;
use df_core::export::{ExportOptions, to_insert, to_markdown, to_text};
use df_driver_api::{Column, Engine, Row};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{TableDelegate, TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::column_copy::lines;
use super::delegate::{GridDelegate, Source};
use super::range::selectable;
use crate::popup::{menu_icon, menu_item};
use crate::preferences;

actions!(grid, [CopySelection]);

/// What a copied row is written as.
#[derive(Clone)]
enum CopyAs {
    /// As a file export writes it.
    File(Format),
    Markdown,
    SqlInsert,
}

const DELIMITED: [(&str, &str, CopyAs); 2] = [
    ("copy-tsv", "Copy (TSV)", CopyAs::File(Format::Tsv)),
    ("copy-csv", "Copy as CSV", CopyAs::File(Format::Csv)),
];
/// After the formats the settings describe.
const OTHERS: [(&str, &str, CopyAs); 3] = [
    ("copy-json", "Copy as JSON", CopyAs::File(Format::Json)),
    ("copy-markdown", "Copy as Markdown", CopyAs::Markdown),
    ("copy-insert", "Copy as SQL INSERT", CopyAs::SqlInsert),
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
    /// The selection as clipboard text: a cell's value alone, a range or a row as `kind`,
    /// or a column's values one per line. Columns are copied as they are shown.
    fn copied(&self, selection: TableSelection, kind: CopyAs) -> Option<String> {
        match selection {
            TableSelection::Cell(row, column) => match self.range(selection) {
                Some(area) => {
                    let (columns, rows) = self.part(&area)?;
                    Some(self.text_of(&columns, &rows, kind))
                }
                None => Some(
                    self.shown_row(row)?
                        .get(self.layout.source(column)?)?
                        .clone()
                        .unwrap_or_default(),
                ),
            },
            TableSelection::Row(row) => {
                let row = self.as_shown(&self.shown_row(row)?);
                Some(self.text_of(&self.as_shown(&self.schema), &[row], kind))
            }
            TableSelection::Column(column) => {
                let values = self.column_values(self.layout.source(column)?)?;
                Some(lines(&values))
            }
            TableSelection::None => None,
        }
    }

    fn text_of(&self, columns: &[Column], rows: &[Row], kind: CopyAs) -> String {
        match kind {
            CopyAs::File(format) => {
                let options = ExportOptions {
                    format,
                    header: true,
                };
                to_text(columns, rows, options)
            }
            CopyAs::Markdown => to_markdown(columns, rows),
            CopyAs::SqlInsert => {
                let table = self.table_name.as_ref();
                let table = table.map(|open| (open.schema.as_str(), open.table.as_str()));
                to_insert(self.engine, table, columns, rows)
            }
        }
    }

    /// A console's result as a file of `format`, and how many rows it has. A file has
    /// every column as the server sent it, as a table's does.
    pub(super) fn result_text(&self, format: Format) -> Option<(String, u64)> {
        let Source::Result(rows) = &self.source else {
            return None;
        };
        let kind = match format {
            Format::Insert(_) => CopyAs::SqlInsert,
            Format::Markdown => CopyAs::Markdown,
            format => CopyAs::File(format),
        };
        Some((self.text_of(&self.schema, rows, kind), rows.len() as u64))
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

/// An item of a copy menu, with the icon of what all of them do.
pub(super) fn copy_item(id: &'static str, label: &'static str) -> PopupMenuItem {
    menu_item(id, label, Some(IconName::Copy), None)
}

pub(super) fn row_menu(
    row: usize,
    engine: Engine,
    menu: PopupMenu,
    cx: &mut Context<TableState<GridDelegate>>,
) -> PopupMenu {
    let own = |(id, label, kind)| (copy_item(id, label), kind);
    let described = preferences::get(cx).csv_formats.iter().map(|format| {
        let item = PopupMenuItem::new(format!("Copy as {}", format.name))
            .icon(menu_icon(Some(IconName::Copy)));
        (item, CopyAs::File(Format::Delimited(format.clone())))
    });
    let others = OTHERS
        .into_iter()
        .filter(|(.., kind)| engine != Engine::MongoDb || !matches!(kind, CopyAs::SqlInsert));
    DELIMITED
        .into_iter()
        .map(own)
        .chain(described)
        .chain(others.map(own))
        .fold(menu, |menu, (item, kind)| {
            let table = cx.weak_entity();
            menu.item(item.on_click(move |_, _, cx| {
                // The table is gone only with its window.
                let _ = table.update(cx, |state, cx| {
                    let text = state
                        .delegate()
                        .copied(TableSelection::Row(row), kind.clone());
                    if let Some(text) = text {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                });
            }))
        })
}

/// The cell of the column shown at `column`, as it can be selected. It opens the row's menu
/// too: the table keeps a right-click on a cell to itself, so its own row menu never hears it.
pub(super) fn with_row_menu(
    row: usize,
    column: usize,
    cell: Option<AnyElement>,
    delegate: &GridDelegate,
    cx: &mut Context<TableState<GridDelegate>>,
) -> impl IntoElement + use<> {
    let table = cx.weak_entity();
    let cell = div()
        .id(SharedString::from(format!("cell-{row}-{column}")))
        .size_full()
        .children(cell);
    selectable(cell, (row, column), delegate, cx)
        .test_support()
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
