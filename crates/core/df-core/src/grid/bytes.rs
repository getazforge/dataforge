//! Columns of bytes: the grid shows their cells as hex, `0x…` on MySQL and SQL Server, which
//! are sent the bytes that text stands for.

use std::ops::Range;

use df_driver_api::{ColumnInfo, Engine};

/// MySQL's types whose cells are bytes.
const MYSQL_BYTE_TYPES: [&str; 7] = [
    "binary",
    "varbinary",
    "tinyblob",
    "blob",
    "mediumblob",
    "longblob",
    "bit",
];

/// SQL Server's, which refuses to read them from text. `timestamp` is `rowversion`.
const MSSQL_BYTE_TYPES: [&str; 4] = ["binary", "varbinary", "image", "timestamp"];

/// The type of the column `name` when its values are sent as bytes, without its length.
/// PostgreSQL and SQLite read the text of theirs themselves.
pub(crate) fn byte_type(
    engine: Engine,
    columns: &[ColumnInfo],
    name: &str,
) -> Option<&'static str> {
    byte_type_of(engine, &columns.iter().find(|c| c.name == name)?.type_name)
}

/// Whether a column of type `type_name`, declared or as results name it, holds bytes.
pub(crate) fn is_bytes(engine: Engine, type_name: &str) -> bool {
    byte_type_of(engine, type_name).is_some()
}

fn byte_type_of(engine: Engine, type_name: &str) -> Option<&'static str> {
    let byte_types: &'static [&str] = match engine {
        Engine::MySql | Engine::MariaDb => &MYSQL_BYTE_TYPES,
        Engine::SqlServer => &MSSQL_BYTE_TYPES,
        _ => return None,
    };
    // The declared type may end in a length, as in `varbinary(16)`.
    let base = type_name.split('(').next()?;
    byte_types.iter().copied().find(|t| *t == base)
}

/// Whether the cells of a column of type `type_name` are bytes on any SQL engine.
pub(crate) fn is_binary(engine: Engine, type_name: &str) -> bool {
    match engine {
        Engine::Postgres => type_name == "bytea",
        // It takes any type name, and holds bytes in a column of any.
        Engine::Sqlite => {
            let name = type_name.to_ascii_lowercase();
            name.contains("blob") || name.contains("binary")
        }
        _ => is_bytes(engine, type_name),
    }
}

/// Where `text` has the hex digits of the bytes it spells, if it does, as the driver of the
/// engine writes them.
pub(crate) fn digits(engine: Engine, type_name: &str, text: &str) -> Option<Range<usize>> {
    let (start, end) = match engine {
        // Its values are typed one by one, and a blob is shown as its literal.
        Engine::Sqlite => ("X'", "'"),
        _ if !is_binary(engine, type_name) => return None,
        Engine::Postgres => ("\\x", ""),
        _ => ("0x", ""),
    };
    let digits = text.strip_prefix(start)?.strip_suffix(end)?;
    let spells = digits.len().is_multiple_of(2) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    spells.then(|| start.len()..start.len() + digits.len())
}

/// The bytes that [`digits`] finds in `text`.
pub(crate) fn of_cell(engine: Engine, type_name: &str, text: &str) -> Option<Vec<u8>> {
    decode_hex(&text[digits(engine, type_name, text)?])
}

/// The bytes of a cell as shown, `0x` and pairs of hex digits.
pub(crate) fn from_shown(text: &str) -> Option<Vec<u8>> {
    decode_hex(text.strip_prefix("0x")?)
}

/// The bytes written by pairs of hex digits; `None` for anything else.
pub(crate) fn decode_hex(digits: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let (pairs, rest) = digits.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[high, low]| u8::try_from(digit(high)? << 4 | digit(low)?).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bytes_of_a_shown_cell() {
        assert_eq!(from_shown("0x"), Some(Vec::new()));
        assert_eq!(from_shown("0x00fF41"), Some(vec![0x00, 0xFF, 0x41]));
    }

    #[test]
    fn refuses_text_that_is_not_hex() {
        for text in [
            "", "41", "0X41", "\\x41", "0x4", "0x414", "0xZZ", "0x4 ", "0x+1", "0xé",
        ] {
            assert_eq!(from_shown(text), None, "{text:?}");
        }
    }
}
