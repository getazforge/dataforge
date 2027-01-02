//! Pasting the clipboard's rows over cells of the open table, as pending edits: the whole
//! block, or nothing and a notice of why.

use std::ops::Range;
use std::rc::Rc;

use df_core::Format;
use df_core::grid::{Staged, Value};
use df_core::import::records;
use df_driver_api::Row;
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::copy::Copied;
use super::delegate::{GridDelegate, Source, Status};
use crate::backend::{PasteAt, PasteRow, Pasted, Place, RowAt};
use crate::notifications::{Level, Notice, notify};

/// What one change may reach, and the text read for it, so that the window stays responsive.
const MAX_CELLS: usize = 20_000;
const MAX_BYTES: usize = 8 << 20;

/// What the status says while cells are staged, and the title of why they were not.
pub(super) type Wording = (&'static str, &'static str);

const PASTE: Wording = ("pasting", "Nothing pasted");

const NOT_FITTING: &str = "The block does not fit in the grid";

impl GridPanel {
    pub(super) fn paste(&mut self, cx: &mut Context<Self>) {
        // An image, say, has no text to paste; the copy of an empty value does.
        let text = cx.read_from_clipboard().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::String(string) => Some(string.text().clone()),
                _ => None,
            })
        });
        let Some(text) = text else {
            return;
        };
        let table = self.table.read(cx);
        let delegate = table.delegate();
        let rows = delegate
            .block(&text, cx)
            .and_then(|block| delegate.pasted_rows(table.selection(), &block));
        match rows {
            Err(why) => refuse(PASTE, why, cx),
            Ok(rows) if rows.is_empty() => {}
            Ok(rows) => self.table.update(cx, |state, cx| {
                state.delegate_mut().send_cells(rows, PASTE, cx);
            }),
        }
    }
}

pub(super) fn refuse((_, title): Wording, why: impl Into<SharedString>, cx: &mut App) {
    notify(Notice::new(Level::Error, title).detail(why), cx);
}

impl GridDelegate {
    /// Whether the rows on screen can take a paste now.
    pub(super) fn takes_paste(&self) -> bool {
        matches!(self.source, Source::Table(_)) && !self.writing && !self.is_applying()
    }

    /// The values `text` stands for: those the grid copied, when it is what the grid last
    /// wrote, else its records as an import reads TSV, with the grid's word for NULL.
    fn block(&self, text: &str, cx: &App) -> Result<Rc<Vec<Row>>, SharedString> {
        let copied = cx.try_global::<Copied>();
        if let Some(copied) = copied.filter(|copied| copied.text == text) {
            return Ok(copied.block.clone());
        }
        if text.len() > MAX_BYTES {
            return Err("The clipboard holds too much text".into());
        }
        let Some(mut format) = Format::Tsv.delimited(false) else {
            return Ok(Rc::default());
        };
        format.null_text = self.look.null_text.to_string();
        let mut block = Vec::new();
        let mut cells = 0;
        for record in records(text, &format) {
            let record = record.map_err(|err| SharedString::from(err.to_string()))?;
            cells += record.len();
            if block.len() >= self.row_count() {
                return Err(NOT_FITTING.into());
            }
            if cells > MAX_CELLS {
                return Err(too_many());
            }
            block.push(record);
        }
        Ok(Rc::new(block))
    }

    /// What `block` changes, pasted on `selection`: one value fills all of it, else the
    /// block starts at its top left cell.
    fn pasted_rows(
        &self,
        selection: TableSelection,
        block: &[Row],
    ) -> Result<Vec<PasteRow>, SharedString> {
        let (count, shown) = (self.row_count(), self.layout.shown().len());
        let Some(area) = self.selected_area(selection, count, shown) else {
            return Ok(Vec::new());
        };
        let width = block.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return Ok(Vec::new());
        }
        let fill = block.len() == 1 && width == 1 && area.cells() > 1;
        let (rows, columns) = if fill {
            let partial = matches!(&self.source, Source::Table(pages) if pages.has_more());
            if partial && matches!(selection, TableSelection::Column(_)) {
                return Err("Not every row of the column is loaded".into());
            }
            (area.rows, area.columns)
        } else {
            let (row, column) = (area.rows.start, area.columns.start);
            (row..row + block.len(), column..column + width)
        };
        if rows.end > count || columns.end > shown {
            return Err(NOT_FITTING.into());
        }
        self.cells_to_set(rows, columns, |offset, across| {
            let value: Option<&Value> = if fill {
                block[0].first()
            } else {
                block[offset].get(across)
            };
            value.cloned().map(Staged::Value)
        })
    }

    /// The changes that give the cells of `rows` and `columns` what `value` says for each,
    /// by its place among them.
    pub(super) fn cells_to_set(
        &self,
        rows: Range<usize>,
        columns: Range<usize>,
        value: impl Fn(usize, usize) -> Option<Staged>,
    ) -> Result<Vec<PasteRow>, SharedString> {
        if rows.len().saturating_mul(columns.len()) > MAX_CELLS {
            return Err(too_many());
        }
        let mut changed = Vec::new();
        for (offset, row) in rows.enumerate() {
            let number = row + 1;
            let Some(mut cell) = self.editable(row, columns.start) else {
                return Err(format!("Row {number} is deleted or not loaded").into());
            };
            let mut cells = Vec::new();
            for (across, position) in columns.clone().enumerate() {
                let (Some(value), Some(source)) =
                    (value(offset, across), self.layout.source(position))
                else {
                    continue;
                };
                cell.column = source;
                // As the editor: a value the cell shows already is no change.
                if !self.holds_already(&cell, &value)
                    && let Some(column) = self.columns.get(source)
                {
                    cells.push((column.name.to_string(), value));
                }
            }
            if cells.is_empty() {
                continue;
            }
            let at = match cell.row {
                Place::Held(held) => PasteAt::Held(RowAt {
                    row: held as u64,
                    shown: cell.shown,
                }),
                Place::New(new) => PasteAt::New(new),
            };
            changed.push(PasteRow { at, number, cells });
        }
        Ok(changed)
    }

    /// Stages `rows`, all of them or none.
    pub(super) fn send_cells(
        &mut self,
        rows: Vec<PasteRow>,
        wording: Wording,
        cx: &mut Context<TableState<Self>>,
    ) {
        // The page that answers has only its own rows' edits.
        let edits: Vec<(u64, String, Staged)> = rows
            .iter()
            .filter_map(|row| match &row.at {
                PasteAt::Held(at) => Some((at.row, &row.cells)),
                PasteAt::New(_) => None,
            })
            .flat_map(|(row, cells)| {
                let cell =
                    move |(column, value): &(String, Staged)| (row, column.clone(), value.clone());
                cells.iter().map(cell)
            })
            .collect();
        let answer = self.backend.paste(rows);
        let generation = self.start_write(wording.0, cx);
        cx.spawn(async move |state, cx| {
            let pasted = answer.await;
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if !delegate.written(generation) {
                    return;
                }
                let next = delegate.next.take();
                delegate.status = Status::Idle(String::new());
                match pasted {
                    Ok(Pasted::Staged(page)) => {
                        delegate.reads += 1;
                        delegate.pending = page.pending;
                        delegate.hold_page(*page);
                        for (row, column, value) in edits {
                            let column = delegate.columns.iter().position(|c| c.name == column);
                            if let (Source::Table(pages), Some(column)) =
                                (&mut delegate.source, column)
                            {
                                pages.set_edit(row, column, value);
                            }
                        }
                        if let Some(next) = next {
                            delegate.run(next, cx);
                        }
                    }
                    Ok(Pasted::Moved(page)) => {
                        delegate.hold_page(*page);
                        delegate.status = Status::Error("The row changed on the server".into());
                    }
                    Ok(Pasted::Refused {
                        row,
                        column,
                        message,
                    }) => refuse(
                        wording,
                        format!("Row {row}, column {column}: {message}"),
                        cx,
                    ),
                    Err(err) => delegate.status = Status::Error(err),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

fn too_many() -> SharedString {
    format!("Up to {MAX_CELLS} cells can change at once").into()
}
