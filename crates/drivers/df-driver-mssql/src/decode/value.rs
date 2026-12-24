//! Turns values into the text SQL Server's `convert` prints, which the grid shows and
//! exports write. Binary values take the `0x` form, as with the other drivers.

use std::fmt::Write as _;

use tiberius::numeric::Numeric;
use tiberius::{ColumnData, ColumnType};

use super::temporal;

pub(super) fn row(row: &tiberius::Row) -> df_driver_api::Row {
    row.cells()
        .map(|(column, data)| cell(column.column_type(), data))
        .collect()
}

/// `None` is SQL NULL.
fn cell(column: ColumnType, data: &ColumnData<'_>) -> Option<String> {
    match data {
        ColumnData::U8(v) => v.map(|v| v.to_string()),
        ColumnData::I16(v) => v.map(|v| v.to_string()),
        ColumnData::I32(v) => v.map(|v| v.to_string()),
        ColumnData::I64(v) => v.map(|v| v.to_string()),
        ColumnData::F32(v) => v.map(|v| v.to_string()),
        // `tiberius` hands money over as a double; it has four decimals.
        ColumnData::F64(v) if matches!(column, ColumnType::Money | ColumnType::Money4) => {
            v.map(|v| format!("{v:.4}"))
        }
        ColumnData::F64(v) => v.map(|v| v.to_string()),
        ColumnData::Bit(v) => v.map(|v| u8::from(v).to_string()),
        ColumnData::String(v) => v.as_deref().map(str::to_owned),
        ColumnData::Guid(v) => v.map(|v| v.to_string().to_uppercase()),
        ColumnData::Binary(v) => v.as_deref().map(hex),
        ColumnData::Numeric(v) => v.map(decimal),
        ColumnData::Xml(v) => v.as_deref().map(ToString::to_string),
        ColumnData::DateTime(v) => v.map(temporal::datetime),
        ColumnData::SmallDateTime(v) => v.map(temporal::small_datetime),
        ColumnData::Date(v) => v.map(temporal::date),
        ColumnData::Time(v) => v.map(temporal::time),
        ColumnData::DateTime2(v) => v.map(temporal::datetime2),
        ColumnData::DateTimeOffset(v) => v.map(temporal::datetime_offset),
    }
}

/// Every digit of the column's scale, and no point when it has none.
fn decimal(value: Numeric) -> String {
    let scale = usize::from(value.scale());
    let sign = if value.value() < 0 { "-" } else { "" };
    let mut digits = format!(
        "{:0width$}",
        value.value().unsigned_abs(),
        width = scale + 1
    );
    if scale > 0 {
        digits.insert(digits.len() - scale, '.');
    }
    format!("{sign}{digits}")
}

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
    use super::*;

    fn text(data: ColumnData<'static>) -> Option<String> {
        cell(ColumnType::Intn, &data)
    }

    #[test]
    fn prints_numbers_bits_and_null() {
        assert_eq!(text(ColumnData::I64(None)), None);
        assert_eq!(
            text(ColumnData::I64(Some(i64::MIN))).as_deref(),
            Some("-9223372036854775808")
        );
        assert_eq!(text(ColumnData::Bit(Some(true))).as_deref(), Some("1"));
        let money = cell(ColumnType::Money, &ColumnData::F64(Some(-1.5)));
        assert_eq!(money.as_deref(), Some("-1.5000"));
        assert_eq!(text(ColumnData::F64(Some(-1.5))).as_deref(), Some("-1.5"));
    }

    #[test]
    fn prints_decimals_with_their_scale() {
        let cases = [
            (1_084_960, 2, "10849.60"),
            (-5, 2, "-0.05"),
            (7, 0, "7"),
            (0, 3, "0.000"),
        ];
        for (value, scale, expected) in cases {
            assert_eq!(decimal(Numeric::new_with_scale(value, scale)), expected);
        }
    }

    #[test]
    fn prints_binary_as_hex() {
        let bytes = ColumnData::Binary(Some(vec![0xde, 0x0a].into()));
        assert_eq!(text(bytes).as_deref(), Some("0xDE0A"));
    }
}
