//! A JSON array with one object per row, keys in column order. Numbers and booleans
//! keep their JSON types and numbers are copied digit for digit, never through a
//! float, so no precision is lost; NULL is `null` and the empty string is `""`.

use df_driver_api::{Column, Engine, Row};

use crate::transfer::Class;

/// The JSON type a column's values take, from the type name its driver reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Copied as the server wrote it.
    Number,
    /// PostgreSQL's `numeric` and floats, written in their shortest form.
    Shortest,
    Bool,
    Text,
}

impl Kind {
    fn of(column: &Column) -> Self {
        match column.type_name.as_str() {
            "numeric" | "float4" | "float8" => Self::Shortest,
            "bool" => Self::Bool,
            "oid" => Self::Number,
            // A year is a date part, and stays text.
            "year" => Self::Text,
            // SQLite takes any words as a type, as in `unsigned big int`. Its affinity
            // rules would also read PostgreSQL's `interval` as an integer.
            name if name.to_ascii_lowercase().ends_with(" int") => Self::Number,
            // No engine is known here: SQL Server's reading is the one that has `money`,
            // and the others' number names mean numbers to it too.
            name => match Class::of(Engine::SqlServer, name) {
                Class::SmallInt
                | Class::Int
                | Class::BigInt
                | Class::UnsignedBig
                | Class::Decimal(_)
                | Class::Real
                | Class::Double => Self::Number,
                _ => Self::Text,
            },
        }
    }
}

pub(super) fn begin(out: &mut Vec<u8>) {
    out.push(b'[');
}

/// `first` is true for the batch that holds the result's first row.
pub(super) fn rows(out: &mut Vec<u8>, columns: &[Column], rows: &[Row], first: bool) {
    let kinds: Vec<Kind> = columns.iter().map(Kind::of).collect();
    for (ix, row) in rows.iter().enumerate() {
        out.extend_from_slice(if first && ix == 0 {
            b"\n  {"
        } else {
            b",\n  {"
        });
        for (col, (column, value)) in columns.iter().zip(row).enumerate() {
            out.extend_from_slice(if col == 0 { b"\n    " } else { b",\n    " });
            string(out, &column.name);
            out.extend_from_slice(b": ");
            value_json(out, kinds[col], value.as_deref());
        }
        out.extend_from_slice(b"\n  }");
    }
}

pub(super) fn end(out: &mut Vec<u8>, wrote_rows: bool) {
    out.extend_from_slice(if wrote_rows { b"\n]\n" } else { b"]\n" });
}

fn value_json(out: &mut Vec<u8>, kind: Kind, value: Option<&str>) {
    match (kind, value) {
        (_, None) => out.extend_from_slice(b"null"),
        // SQLite's declared types are only hints and MySQL's `zerofill` pads with zeros,
        // so a value that is no JSON number stays a string.
        (Kind::Number, Some(text)) if serde_json::from_str::<serde_json::Number>(text).is_ok() => {
            out.extend_from_slice(text.as_bytes());
        }
        (Kind::Shortest, Some(text)) => shortest(out, text),
        (Kind::Bool, Some("t")) => out.extend_from_slice(b"true"),
        (Kind::Bool, Some("f")) => out.extend_from_slice(b"false"),
        (_, Some(text)) => string(out, text),
    }
}

/// Writes a decimal in its shortest exact form with at least one fractional digit
/// (`1.50` → `1.5`, `-2` → `-2.0`); one with an exponent is already short. NaN and
/// infinities have no JSON number and stay strings.
fn shortest(out: &mut Vec<u8>, text: &str) {
    if serde_json::from_str::<serde_json::Number>(text).is_err() {
        return string(out, text);
    }
    if text.contains(['e', 'E']) {
        return out.extend_from_slice(text.as_bytes());
    }
    let short = match text.split_once('.') {
        None => format!("{text}.0"),
        Some((whole, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            format!(
                "{whole}.{}",
                if fraction.is_empty() { "0" } else { fraction }
            )
        }
    };
    out.extend_from_slice(short.as_bytes());
}

fn string(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    for ch in text.chars() {
        match ch {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if u32::from(c) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", u32::from(c)).as_bytes())
            }
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(value: Option<&str>, kind: Kind) -> String {
        let mut out = Vec::new();
        value_json(&mut out, kind, value);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn decimals_are_exact_and_shortest() {
        assert_eq!(json(Some("1.50"), Kind::Shortest), "1.5");
        assert_eq!(json(Some("-2.00"), Kind::Shortest), "-2.0");
        assert_eq!(json(Some("7"), Kind::Shortest), "7.0");
        assert_eq!(
            json(Some("12345678901234567890.123"), Kind::Shortest),
            "12345678901234567890.123"
        );
        assert_eq!(json(Some("NaN"), Kind::Shortest), "\"NaN\"");
    }

    #[test]
    fn floats_keep_their_exponent() {
        assert_eq!(json(Some("1e+30"), Kind::Shortest), "1e+30");
        assert_eq!(json(Some("-1.5e-07"), Kind::Shortest), "-1.5e-07");
        for text in ["Infinity", "-Infinity"] {
            assert_eq!(json(Some(text), Kind::Shortest), format!("\"{text}\""));
        }
    }

    /// Writes `value` as a column of each type, which all give `expected`.
    fn assert_written(type_names: &[&str], value: &str, expected: &str) {
        for type_name in type_names {
            let column = Column {
                name: "c".into(),
                type_name: (*type_name).into(),
            };
            let written = json(Some(value), Kind::of(&column));
            assert_eq!(written, expected, "{type_name} {value}");
        }
    }

    #[test]
    fn mysql_and_mariadb_numbers() {
        let names = [
            "tinyint",
            "smallint",
            "mediumint",
            "int",
            "bigint",
            "bigint unsigned",
            "int unsigned",
            "decimal",
            "decimal unsigned",
            "float",
            "double",
        ];
        assert_written(&names, "7", "7");
        assert_written(&["double"], "1e30", "1e30");
        assert_written(&["int unsigned"], "007", "\"007\"");
        assert_written(&["year", "bit", "varchar"], "7", "\"7\"");
    }

    #[test]
    fn a_mysql_decimal_keeps_its_digits() {
        assert_written(&["decimal"], "12345678.90", "12345678.90");
    }

    #[test]
    fn sql_server_numbers() {
        let names = [
            "tinyint",
            "smallint",
            "int",
            "bigint",
            "decimal",
            "numeric",
            "real",
            "float",
            "money",
            "smallmoney",
        ];
        // `numeric` is PostgreSQL's name too, so it is written as PostgreSQL's is.
        assert_written(&names, "7.5", "7.5");
        assert_written(&["float"], "inf", "\"inf\"");
        assert_written(&["bit"], "1", "\"1\"");
    }

    #[test]
    fn sqlite_numbers_are_named_as_declared() {
        let names = [
            "INTEGER",
            "REAL",
            "DECIMAL(10,2)",
            "Double",
            "UNSIGNED BIG INT",
        ];
        assert_written(&names, "7", "7");
        // The names the driver gives to columns without a declared type.
        assert_written(&["integer", "real"], "7", "7");
        assert_written(&["text", "blob", "interval", "point"], "7", "\"7\"");
        // A column holds what it was given, whatever it is declared as.
        assert_written(&["INTEGER"], "seven", "\"seven\"");
    }

    #[test]
    fn mongodb_numbers() {
        assert_written(&["int", "long", "double", "decimal"], "7", "7");
        assert_written(&["double"], "NaN", "\"NaN\"");
    }

    #[test]
    fn postgres_numbers() {
        assert_written(&["int2", "int4", "int8", "oid"], "7", "7");
        assert_written(&["numeric", "float4", "float8"], "7.50", "7.5");
        assert_written(&["_int4", "money"], "$7.00", "\"$7.00\"");
    }

    #[test]
    fn null_empty_and_escapes() {
        assert_eq!(json(None, Kind::Text), "null");
        assert_eq!(json(Some(""), Kind::Text), "\"\"");
        assert_eq!(
            json(Some("a\"b\\c\nd\u{1}"), Kind::Text),
            "\"a\\\"b\\\\c\\nd\\u0001\""
        );
        assert_eq!(json(Some("t"), Kind::Bool), "true");
    }

    #[test]
    fn rows_are_indented_objects() {
        let columns = [Column {
            name: "id".into(),
            type_name: "int4".into(),
        }];
        let mut out = Vec::new();
        begin(&mut out);
        rows(&mut out, &columns, &[vec![Some("1".into())]], true);
        rows(&mut out, &columns, &[vec![Some("2".into())]], false);
        end(&mut out, true);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "[\n  {\n    \"id\": 1\n  },\n  {\n    \"id\": 2\n  }\n]\n"
        );
    }
}
