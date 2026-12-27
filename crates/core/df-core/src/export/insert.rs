//! Writes rows held in memory as INSERT statements.

use df_driver_api::{Column, Engine, Row};

use crate::grid::quoting::{literal, quote_for};

/// Stands for the table of rows that come from none that is known, as a query's do.
pub(super) const UNKNOWN_TABLE: &str = "my_table";

/// One `insert` per row into `table`, a schema and a name, as `engine` writes it.
/// NULL is `null`; every other value is a string literal, as an import sends it.
pub fn to_insert(
    engine: Engine,
    table: Option<(&str, &str)>,
    columns: &[Column],
    batch: &[Row],
) -> String {
    let table = match table {
        Some(table) => qualified(engine, table),
        None => UNKNOWN_TABLE.to_owned(),
    };
    statements(engine, &table, columns, batch)
}

/// A schema and a name, as a statement writes them.
pub(super) fn qualified(engine: Engine, (schema, name): (&str, &str)) -> String {
    let quote = quote_for(engine);
    format!("{}.{}", quote(schema), quote(name))
}

/// `value` as a statement writes it: `null`, or a string literal.
pub(super) fn value(engine: Engine, value: Option<&str>) -> String {
    match value {
        Some(text) => literal(engine, text),
        None => "null".to_owned(),
    }
}

/// [`to_insert`] into a table named as the statement is to write it.
pub(super) fn statements(engine: Engine, table: &str, columns: &[Column], batch: &[Row]) -> String {
    let quote = quote_for(engine);
    let names: Vec<_> = columns.iter().map(|column| quote(&column.name)).collect();
    let into = format!("insert into {table} ({}) values", names.join(", "));
    batch
        .iter()
        .map(|row| {
            let values: Vec<_> = row.iter().map(|v| value(engine, v.as_deref())).collect();
            format!("{into} ({});\n", values.join(", "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NULL, the empty string, `|`, quotes, a backslash, a line break, both together
    /// and non-ASCII text, into names that need quoting.
    fn insert(engine: Engine) -> String {
        let values = [
            None,
            Some(""),
            Some("a|b"),
            Some("it's \"so\""),
            Some(r"C:\tmp"),
            Some("one\ntwo"),
            Some("end\\\nnext"),
            Some("ñandú 😀"),
        ];
        let columns: Vec<Column> = ["id", "Note", "p", "q", "s", "l", "c", "order"]
            .map(|name| Column {
                name: name.into(),
                type_name: "text".into(),
            })
            .into();
        let row = values.map(|value| value.map(str::to_owned)).to_vec();
        to_insert(engine, Some(("s", "My Table")), &columns, &[row])
    }

    #[test]
    fn postgres_and_sqlite_double_quotes_and_keep_backslashes() {
        let expected = "insert into s.\"My Table\" (id, \"Note\", p, q, s, l, c, \"order\") values \
             (null, '', 'a|b', 'it''s \"so\"', 'C:\\tmp', 'one\ntwo', 'end\\\nnext', 'ñandú 😀');\n";
        assert_eq!(insert(Engine::Postgres), expected);
        assert_eq!(insert(Engine::Sqlite), expected);
    }

    #[test]
    fn mysql_escapes_backslashes_and_writes_names_in_backticks() {
        assert_eq!(
            insert(Engine::MySql),
            "insert into `s`.`My Table` (`id`, `Note`, `p`, `q`, `s`, `l`, `c`, `order`) values \
             (null, '', 'a|b', 'it''s \"so\"', 'C:\\\\tmp', 'one\ntwo', 'end\\\\\nnext', 'ñandú 😀');\n"
        );
    }

    #[test]
    fn sql_server_writes_unicode_literals_and_names_in_brackets() {
        assert_eq!(
            insert(Engine::SqlServer),
            "insert into [s].[My Table] ([id], [Note], [p], [q], [s], [l], [c], [order]) values \
             (null, N'', N'a|b', N'it''s \"so\"', N'C:\\tmp', N'one\ntwo', N'end\\\\\n\nnext', N'ñandú 😀');\n"
        );
    }

    #[test]
    fn writes_one_statement_per_row_into_a_placeholder_without_a_table() {
        let columns = [Column {
            name: "id".into(),
            type_name: "int4".into(),
        }];
        let rows = [vec![Some("1".into())], vec![None]];
        assert_eq!(
            to_insert(Engine::Postgres, None, &columns, &rows),
            "insert into my_table (id) values ('1');\ninsert into my_table (id) values (null);\n"
        );
    }
}
