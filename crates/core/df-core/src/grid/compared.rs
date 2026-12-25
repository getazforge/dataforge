//! Which shown values find a keyless row again. A locator says where a row is, not which
//! row is there: another one may have taken its place, or another client changed it. So
//! an update or delete also matches the values the grid showed (#56).

use df_driver_api::{ColumnInfo, Engine};

use super::bytes;

/// PostgreSQL's types whose cells are the exact text of the value. The driver has no
/// text for most of the others, and floating point, json and xml do not compare.
const PG_TYPES: [&str; 17] = [
    "bool",
    "int2",
    "int4",
    "int8",
    "oid",
    "numeric",
    "text",
    "varchar",
    "bpchar",
    "name",
    "char",
    "bytea",
    "uuid",
    "date",
    "time",
    "timestamp",
    "timestamptz",
];

/// SQL Server's. Left out: `real`, `float`, `text`, `ntext`, `image`, `xml`,
/// `sql_variant` and the CLR types (spatial, `hierarchyid`).
const MSSQL_TYPES: [&str; 22] = [
    "tinyint",
    "smallint",
    "int",
    "bigint",
    "bit",
    "decimal",
    "numeric",
    "money",
    "smallmoney",
    "uniqueidentifier",
    "date",
    "time",
    "datetime",
    "smalldatetime",
    "datetime2",
    "datetimeoffset",
    "char",
    "varchar",
    "nchar",
    "nvarchar",
    "binary",
    "varbinary",
];

/// Whether the cell `value` of `column`, shown under the result type `shown_type`, equals
/// what the server holds when sent back to it. The one list of what is left out.
pub(super) fn comparable(
    engine: Engine,
    column: &ColumnInfo,
    shown_type: &str,
    value: Option<&str>,
) -> bool {
    // Bytes that are not text in the column's encoding were replaced to show them.
    if value.is_some_and(|v| v.contains(char::REPLACEMENT_CHARACTER)) {
        return false;
    }
    match engine {
        Engine::Postgres => {
            // `infinity` and years before 1 have no text the server reads back.
            let unreadable = matches!(shown_type, "date" | "time" | "timestamp" | "timestamptz")
                && value.is_some_and(|v| v.starts_with(['<', '-']));
            !unreadable && (!column.enum_labels.is_empty() || PG_TYPES.contains(&shown_type))
        }
        Engine::SqlServer => match shown_type {
            // The column type, not an alias of it: only then are the bytes sent as bytes.
            "binary" | "varbinary" => {
                bytes::byte_type(engine, std::slice::from_ref(column), &column.name).is_some()
            }
            // `money` is read through a double, exact up to 15 digits.
            "money" => value.is_none_or(|v| v.bytes().filter(u8::is_ascii_digit).count() <= 15),
            _ => MSSQL_TYPES.contains(&shown_type),
        },
        Engine::Sqlite => comparable_in_sqlite(&column.type_name, value),
        // MySQL has no row locator.
        _ => false,
    }
}

/// SQLite types each value, not each column, so floating point is told by the value, except
/// where the declared type turns every number into text or into a real.
fn comparable_in_sqlite(declared: &str, value: Option<&str>) -> bool {
    let declared = declared.to_ascii_uppercase();
    let has = |parts: &[&str]| parts.iter().any(|part| declared.contains(part));
    // SQLite's affinity rules, in their order.
    if !has(&["INT"]) {
        if has(&["CHAR", "CLOB", "TEXT"]) {
            return true;
        }
        if has(&["REAL", "FLOA", "DOUB"]) {
            return false;
        }
    }
    value.is_none_or(|v| v.parse::<i64>().is_ok() || v.parse::<f64>().is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compared(engine: Engine, declared: &str, shown: &str, value: &str) -> bool {
        let column = ColumnInfo {
            name: "c".into(),
            type_name: declared.into(),
            nullable: true,
            enum_labels: Vec::new(),
        };
        comparable(engine, &column, shown, Some(value))
    }

    /// Declared type, result type, shown value and whether it is compared.
    type Case<'a> = (&'a str, &'a str, &'a str, bool);

    fn check(engine: Engine, cases: &[Case]) {
        for &(declared, shown, value, expected) in cases {
            let found = compared(engine, declared, shown, value);
            assert_eq!(found, expected, "{engine:?} {declared} {value:?}");
        }
    }

    #[test]
    fn postgres_compares_only_the_types_it_prints_exactly() {
        check(
            Engine::Postgres,
            &[
                ("integer", "int4", "1", true),
                ("character varying(5)", "varchar", "a", true),
                (
                    "timestamp with time zone",
                    "timestamptz",
                    "2025-01-02 03:04:05+00",
                    true,
                ),
                ("date", "date", "<date value, 4 bytes>", false),
                ("date", "date", "-000043-03-15", false),
                ("text", "text", "<b>", true),
                ("double precision", "float8", "1.5", false),
                ("real", "float4", "1.5", false),
                ("json", "json", "{}", false),
                ("jsonb", "jsonb", "{}", false),
                ("xml", "xml", "<a/>", false),
                ("point", "point", "<point value, 16 bytes>", false),
                ("integer[]", "_int4", "<_int4 value, 24 bytes>", false),
                ("text", "text", "a\u{FFFD}", false),
            ],
        );
    }

    #[test]
    fn sql_server_leaves_out_what_does_not_compare() {
        check(
            Engine::SqlServer,
            &[
                ("nvarchar(10)", "nvarchar", "a", true),
                ("datetime", "datetime", "2025-01-02 03:04:05.007", true),
                ("varbinary(8)", "varbinary", "0x41", true),
                ("timestamp", "binary", "0x0000000000000001", true),
                ("my_binary_alias", "varbinary", "0x41", false),
                ("money", "money", "10.5000", true),
                ("money", "money", "922337203685477.6000", false),
                ("float", "float", "1.5", false),
                ("real", "real", "1.5", false),
                ("text", "text", "a", false),
                ("ntext", "ntext", "a", false),
                ("image", "image", "0x41", false),
                ("xml", "xml", "<a/>", false),
                ("geography", "udt", "0x41", false),
                ("sql_variant", "sql_variant", "1", false),
            ],
        );
    }

    #[test]
    fn sqlite_tells_floating_point_by_the_value_outside_text_columns() {
        check(
            Engine::Sqlite,
            &[
                ("varchar(5)", "", "1.5", true),
                ("text", "", "a", true),
                ("int", "", "7", true),
                ("", "", "7", true),
                ("", "", "a", true),
                ("", "", "1.5", false),
                ("decimal(10,2)", "", "9.99", false),
                ("double", "", "a", false),
            ],
        );
    }
}
