//! Copying the selection to the clipboard: the copy chord, and a row's copy menu; and the
//! grid's clipboard actions.
//! What a column copies is in `column_copy`.

use std::rc::Rc;

use df_core::Format;
use df_core::export::{ExportOptions, to_insert, to_markdown, to_text};
use df_driver_api::{Column, Engine, Row};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Copy, Cut, Paste};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::column_copy::lines;
use super::delegate::{GridDelegate, Source};
use super::editor::{SetNull, Surface};
use crate::popup::{menu_icon, menu_item};
use crate::preferences;

actions!(grid, [CopySelection]);

/// What the grid last put on the clipboard as a cell, a column or TSV. A paste of that text
/// takes these values: the text does not say which of its lines names the columns, and a
/// cell or a column is written unquoted.
pub(super) struct Copied {
    pub text: String,
    pub block: Rc<Vec<Row>>,
}

impl Global for Copied {}

fn put((text, block): (String, Vec<Row>), cx: &mut App) {
    cx.set_global(Copied {
        text: text.clone(),
        block: Rc::new(block),
    });
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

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
    /// Handles copy and cut while there is something for them, which is how the main menu
    /// and the palette know whether to offer them.
    pub(super) fn on_clipboard(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        let table = self.table.read(cx);
        let selection = table.selection();
        if selection == TableSelection::None {
            return grid;
        }
        // Only a cell alone can be emptied in one change.
        let cuts = table.delegate().range(selection).is_none()
            && self.editable(Surface::Cells, cx).is_some();
        let area = table.delegate().area(selection, cx);
        let pastes = table.delegate().takes_paste()
            && area.is_some_and(|area| self.view.shows_cells_of(area.rows.start, cx));
        let grid = if pastes {
            grid.on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
        } else {
            grid
        };
        let grid = grid
            .on_action(cx.listener(|this, _: &CopySelection, _, cx| this.copy_selection(cx)))
            // The window copies its selected text for this one, so it says nothing of the grid.
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selection(cx)));
        if cuts {
            grid.on_action(cx.listener(|this, _: &Cut, window, cx| {
                this.copy_selection(cx);
                this.set_null(&SetNull, window, cx);
            }))
        } else {
            grid
        }
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        if let Some(copied) = table
            .delegate()
            .copied(table.selection(), CopyAs::File(Format::Tsv))
        {
            put(copied, cx);
        }
    }
}

impl GridDelegate {
    /// The selection as clipboard text: a cell's value alone, a range or a row as `kind`,
    /// or a column's values one per line; and the values written. Columns are copied as
    /// they are shown.
    fn copied(&self, selection: TableSelection, kind: CopyAs) -> Option<(String, Vec<Row>)> {
        match selection {
            TableSelection::Cell(row, column) => match self.range(selection) {
                Some(area) => {
                    let (columns, rows) = self.part(&area)?;
                    Some((self.text_of(&columns, &rows, kind), rows))
                }
                None => {
                    let row = self.shown_row(row)?;
                    let value = row.get(self.layout.source(column)?)?.clone();
                    Some((value.clone().unwrap_or_default(), vec![vec![value]]))
                }
            },
            TableSelection::Row(row) => {
                let rows = vec![self.as_shown(&self.shown_row(row)?)];
                Some((
                    self.text_of(&self.as_shown(&self.schema), &rows, kind),
                    rows,
                ))
            }
            TableSelection::Column(column) => {
                let values = self.column_values(self.layout.source(column)?)?;
                let rows = values.iter().map(|value| vec![value.clone()]).collect();
                Some((lines(&values), rows))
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

    /// The row's values as the grid shows them, pending changes included; `None`
    /// while its page is not held.
    pub(super) fn shown_row(&self, row: usize) -> Option<Row> {
        match &self.source {
            Source::Empty => None,
            Source::Table(pages) => {
                let mut values = pages.row(row as u64)?.clone();
                for (column, value) in values.iter_mut().enumerate() {
                    if let Some(edit) = pages.edit(row as u64, column) {
                        value.clone_from(edit.value());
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
                    let copied = state
                        .delegate()
                        .copied(TableSelection::Row(row), kind.clone());
                    if let Some(copied) = copied {
                        if matches!(kind, CopyAs::File(Format::Tsv)) {
                            put(copied, cx);
                        } else {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.0));
                        }
                    }
                });
            }))
        })
}
