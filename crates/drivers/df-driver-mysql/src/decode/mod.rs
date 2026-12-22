//! Turns values into the text MySQL itself prints, which the grid shows and exports
//! write. Prepared statements answer in MySQL's binary protocol and the others in its
//! text protocol, where every value is already text.

mod types;

use std::fmt::Write as _;

use mysql_async::consts::ColumnType;
use mysql_async::{Column, Row, Value};

pub(crate) use types::type_name;

pub(crate) fn text_row(row: Row) -> df_driver_api::Row {
    let columns = row.columns();
    row.unwrap_raw()
        .into_iter()
        .zip(columns.iter())
        .map(|(value, column)| value.and_then(|value| cell_text(value, column)))
        .collect()
}

/// `None` is SQL NULL.
fn cell_text(value: Value, column: &Column) -> Option<String> {
    Some(match value {
        Value::NULL => return None,
        Value::Bytes(bytes) if types::is_binary(column) => hex(&bytes),
        Value::Bytes(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Value::Int(v) => v.to_string(),
        Value::UInt(v) => v.to_string(),
        Value::Float(v) => v.to_string(),
        Value::Double(v) => v.to_string(),
        Value::Date(year, month, day, hour, minute, second, micros) => {
            let date = format!("{year:04}-{month:02}-{day:02}");
            if column.column_type() == ColumnType::MYSQL_TYPE_DATE {
                date
            } else {
                let fraction = fraction(micros, column.decimals());
                format!("{date} {hour:02}:{minute:02}:{second:02}{fraction}")
            }
        }
        Value::Time(negative, days, hours, minutes, seconds, micros) => {
            let sign = if negative { "-" } else { "" };
            let hours = u64::from(days) * 24 + u64::from(hours);
            let fraction = fraction(micros, column.decimals());
            format!("{sign}{hours:02}:{minutes:02}:{seconds:02}{fraction}")
        }
    })
}

/// As many fraction digits as the column declares, up to microseconds.
fn fraction(micros: u32, decimals: u8) -> String {
    let digits = usize::from(decimals.min(6));
    if digits == 0 {
        return String::new();
    }
    let mut text = format!(".{micros:06}");
    text.truncate(digits + 1);
    text
}

/// The `0x` form MySQL's own client prints.
fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 + bytes.len() * 2);
    text.push_str("0x");
    for byte in bytes {
        let _ = write!(text, "{byte:02X}");
    }
    text
}

#[cfg(test)]
mod tests {
    use mysql_async::consts::ColumnFlags;

    use super::*;

    /// The character set number of `binary`, and of `utf8mb4_general_ci`.
    const BINARY: u16 = 63;
    const UTF8: u16 = 45;

    fn column(ty: ColumnType) -> Column {
        Column::new(ty).with_character_set(BINARY)
    }

    fn text(value: Value, column: &Column) -> Option<String> {
        cell_text(value, column)
    }

    #[test]
    fn prints_numbers_and_null() {
        let bigint = column(ColumnType::MYSQL_TYPE_LONGLONG);
        assert_eq!(text(Value::NULL, &bigint), None);
        assert_eq!(
            text(Value::UInt(u64::MAX), &bigint).as_deref(),
            Some("18446744073709551615")
        );
        assert_eq!(text(Value::Int(-7), &bigint).as_deref(), Some("-7"));
        let decimal = column(ColumnType::MYSQL_TYPE_NEWDECIMAL);
        assert_eq!(
            text(Value::Bytes(b"10849.60".to_vec()), &decimal).as_deref(),
            Some("10849.60")
        );
    }

    #[test]
    fn prints_temporal_values_with_the_columns_precision() {
        let date = column(ColumnType::MYSQL_TYPE_DATE);
        assert_eq!(
            text(Value::Date(2025, 1, 2, 0, 0, 0, 0), &date).as_deref(),
            Some("2025-01-02")
        );
        let datetime = column(ColumnType::MYSQL_TYPE_DATETIME).with_decimals(3);
        assert_eq!(
            text(Value::Date(2025, 1, 2, 3, 4, 5, 60_000), &datetime).as_deref(),
            Some("2025-01-02 03:04:05.060")
        );
        let time = column(ColumnType::MYSQL_TYPE_TIME);
        assert_eq!(
            text(Value::Time(true, 1, 2, 3, 4, 0), &time).as_deref(),
            Some("-26:03:04")
        );
    }

    #[test]
    fn prints_binary_strings_as_hex_and_text_as_it_is() {
        let blob = column(ColumnType::MYSQL_TYPE_BLOB).with_flags(ColumnFlags::BINARY_FLAG);
        let bytes = Value::Bytes(vec![0xde, 0xad]);
        assert_eq!(text(bytes.clone(), &blob).as_deref(), Some("0xDEAD"));
        assert_eq!(type_name(&blob), "blob");
        let long_text = blob.with_character_set(UTF8);
        assert_eq!(
            text(Value::Bytes(b"paid".to_vec()), &long_text).as_deref(),
            Some("paid")
        );
        assert_eq!(type_name(&long_text), "text");
        let unsigned =
            column(ColumnType::MYSQL_TYPE_LONGLONG).with_flags(ColumnFlags::UNSIGNED_FLAG);
        assert_eq!(type_name(&unsigned), "bigint unsigned");
    }
}
