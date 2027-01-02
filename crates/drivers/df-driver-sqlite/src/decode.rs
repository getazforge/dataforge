//! Turns values into display text by the type each value has, not the column's.

use std::fmt::Write as _;

use df_driver_api::{Column, DriverError, Row};
use rusqlite::types::ValueRef;

use crate::error;

pub(crate) fn text_row(row: &rusqlite::Row<'_>, width: usize) -> Result<Row, DriverError> {
    (0..width)
        .map(|i| row.get_ref(i).map(cell_text).map_err(error::from_sqlite))
        .collect()
}

/// Names each column that has no declared type by the storage class of `row`'s value in
/// it; a NULL leaves it for a later row.
pub(crate) fn name_untyped(row: &rusqlite::Row<'_>, columns: &mut [Column]) {
    let untyped = columns.iter_mut().enumerate();
    for (i, column) in untyped.filter(|(_, column)| column.type_name.is_empty()) {
        let class = match row.get_ref(i) {
            Ok(ValueRef::Integer(_)) => "integer",
            Ok(ValueRef::Real(_)) => "real",
            Ok(ValueRef::Text(_)) => "text",
            Ok(ValueRef::Blob(_)) => "blob",
            Ok(ValueRef::Null) | Err(_) => continue,
        };
        column.type_name = class.to_owned();
    }
}

/// `None` is SQL NULL.
fn cell_text(value: ValueRef<'_>) -> Option<String> {
    Some(match value {
        ValueRef::Null => return None,
        ValueRef::Integer(v) => v.to_string(),
        // `Debug` keeps the point of a whole number: `1.0` stays a real.
        ValueRef::Real(v) => format!("{v:?}"),
        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        ValueRef::Blob(bytes) => blob_literal(bytes),
    })
}

/// SQLite's own blob literal.
fn blob_literal(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(3 + bytes.len() * 2);
    text.push_str("X'");
    for byte in bytes {
        // Writing to a `String` does not fail.
        let _ = write!(text, "{byte:02X}");
    }
    text.push('\'');
    text
}
