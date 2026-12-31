//! A workbook of one sheet, compressed as its rows come: it holds one row and what is
//! still to be sent to the file. A value takes the type of its column when a cell holds it
//! exactly, and is text otherwise, so no digit is lost.

mod cell;

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use df_driver_api::{Column, Engine, Row};
use rust_xlsxwriter::{Format as CellFormat, Workbook, XlsxError};

use crate::CoreError;
use crate::transfer::Class;
use cell::Cell;

/// Rows a sheet holds, the header included.
const MAX_ROWS: u32 = 1_048_576;
/// UTF-16 units in the longest name of a sheet.
const MAX_NAME: usize = 31;
/// The sheet of rows that come from no known table.
const RESULT: &str = "Result";

/// What the workbook has written and the file has not. The workbook owns its writer, so
/// they share it.
#[derive(Clone, Default)]
struct Pending(Arc<Mutex<Vec<u8>>>);

impl Pending {
    fn bytes(&self) -> MutexGuard<'_, Vec<u8>> {
        // Bytes are only appended and taken: a panic elsewhere leaves them whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Write for Pending {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes().write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) struct Sheet {
    workbook: Workbook,
    pending: Pending,
    /// Each column's name and what it holds.
    columns: Vec<(String, Class)>,
    /// The formats of dates, by their pattern.
    formats: HashMap<String, CellFormat>,
    /// Where the next row goes.
    next: u32,
    header: bool,
}

impl Sheet {
    /// `table` is the name of the rows' table, when it is known.
    pub fn new(
        engine: Engine,
        table: Option<&str>,
        columns: &[Column],
        header: bool,
    ) -> Result<Self, CoreError> {
        let pending = Pending::default();
        let mut workbook = Workbook::new();
        workbook.save_to_writer_start(pending.clone())?;
        let sheet = workbook.add_worksheet_with_streaming()?;
        sheet.set_name(sheet_name(table.unwrap_or(RESULT)))?;
        let columns: Vec<_> = columns
            .iter()
            .map(|column| (column.name.clone(), Class::of(engine, &column.type_name)))
            .collect();
        for (at, (name, class)) in (0..).zip(&columns) {
            // A date that does not fit shows as `####`.
            if let Some(width) = cell::width(*class) {
                sheet.set_column_width(at, width)?;
            }
            if header {
                sheet.write_string(0, at, name)?;
            }
        }
        Ok(Self {
            workbook,
            pending,
            columns,
            formats: HashMap::new(),
            next: u32::from(header),
            header,
        })
    }

    /// Adds `batch`, and to `out` the part of the file that is ready.
    pub fn rows(&mut self, out: &mut Vec<u8>, batch: &[Row]) -> Result<(), CoreError> {
        let sheet = self.workbook.worksheet_from_index(0)?;
        for row in batch {
            let number = u64::from(self.next) + u64::from(!self.header);
            if self.next == MAX_ROWS {
                return Err(CoreError::SheetFull { row: number });
            }
            for (at, ((name, class), value)) in (0..).zip(self.columns.iter().zip(row)) {
                let Some(text) = value else { continue };
                let written = match cell::of(*class, text) {
                    Cell::Number(number) => sheet.write_number(self.next, at, number),
                    Cell::Bool(value) => sheet.write_boolean(self.next, at, value),
                    Cell::Moment { serial, pattern } => {
                        let format = self.formats.entry(pattern).or_insert_with_key(|pattern| {
                            CellFormat::new().set_num_format(pattern.as_str())
                        });
                        sheet.write_number_with_format(self.next, at, serial, format)
                    }
                    Cell::Text => sheet.write_string(self.next, at, text),
                };
                written.map_err(|error| match error {
                    XlsxError::MaxStringLengthExceeded => CoreError::CellTooLong {
                        row: number,
                        column: name.clone(),
                    },
                    error => error.into(),
                })?;
            }
            self.next += 1;
        }
        out.append(&mut self.pending.bytes());
        Ok(())
    }

    /// Adds the rest of the file to `out`.
    pub fn end(mut self, out: &mut Vec<u8>) -> Result<(), CoreError> {
        self.workbook.save_to_writer_finish()?;
        out.append(&mut self.pending.bytes());
        Ok(())
    }
}

/// The file of rows already held in memory, which come from no known table.
pub fn to_xlsx(engine: Engine, columns: &[Column], rows: &[Row]) -> Result<Vec<u8>, CoreError> {
    let mut out = Vec::new();
    let mut sheet = Sheet::new(engine, None, columns, true)?;
    sheet.rows(&mut out, rows)?;
    sheet.end(&mut out)?;
    Ok(out)
}

/// `table` as a sheet can be called: at most 31 characters, without the ones Excel
/// refuses, and not the name it keeps for itself.
fn sheet_name(table: &str) -> String {
    let mut name = String::new();
    for char in table.chars() {
        let char = match char {
            '*' | '?' | ':' | '[' | ']' | '\\' | '/' | '\'' => '_',
            char if char.is_control() => '_',
            char => char,
        };
        if name.encode_utf16().count() + char.len_utf16() > MAX_NAME {
            break;
        }
        name.push(char);
    }
    if name.eq_ignore_ascii_case("history") {
        name.push('_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_takes_the_table_name_excel_accepts() {
        for (table, sheet) in [
            ("orders", "orders"),
            ("it's a/b [1]?", "it_s a_b _1__"),
            ("History", "History_"),
        ] {
            assert_eq!(sheet_name(table), sheet);
        }
        let long = sheet_name(&"😀".repeat(20));
        assert_eq!(long, "😀".repeat(15));
        assert!(rust_xlsxwriter::utility::check_sheet_name(&long).is_ok());
    }

    #[test]
    fn a_row_past_the_last_of_a_sheet_is_refused_by_its_number() {
        let columns = [Column {
            name: "id".into(),
            type_name: "int4".into(),
        }];
        // Even one with nothing to write.
        let row = vec![None];
        for (header, refused) in [(true, 1_048_576), (false, 1_048_577)] {
            let mut sheet = Sheet::new(Engine::Postgres, None, &columns, header).unwrap();
            sheet.next = MAX_ROWS - 1;

            let last = sheet.rows(&mut Vec::new(), std::slice::from_ref(&row));
            let past = sheet.rows(&mut Vec::new(), std::slice::from_ref(&row));

            assert!(last.is_ok());
            assert!(matches!(past, Err(CoreError::SheetFull { row }) if row == refused));
        }
    }
}
