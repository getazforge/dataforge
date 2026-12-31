//! Writes rows held in memory as UPDATE statements that find each row by its key.

use df_driver_api::{Column, Engine, Row};

use super::where_clause::condition;
use super::{Table, insert};
use crate::CoreError;
use crate::grid::quoting::quote_for;

/// One `update` per row of `table`, a schema and a name, as `engine` writes it: every
/// column outside `key` is set, and the row is found by `key`. Refused without a table,
/// without a key among `columns`, or with no column left to set.
pub fn to_update(
    engine: Engine,
    table: Option<(&str, &str)>,
    key: &[String],
    columns: &[Column],
    batch: &[Row],
) -> Result<String, CoreError> {
    let table = table.ok_or(CoreError::NoUpdateKey)?;
    let name = insert::qualified(engine, table);
    let table = Table {
        name: &name,
        bare_name: table.1,
        key,
        columns: columns.len(),
    };
    statements(engine, &table, columns, batch)
}

/// [`to_update`] for a table named as the statement is to write it.
pub(super) fn statements(
    engine: Engine,
    table: &Table,
    columns: &[Column],
    batch: &[Row],
) -> Result<String, CoreError> {
    // A key column that is not there would widen the WHERE to other rows.
    let key: Option<Vec<usize>> = table
        .key
        .iter()
        .map(|name| columns.iter().position(|column| column.name == *name))
        .collect();
    let key = key
        .filter(|_| table.can_update())
        .ok_or(CoreError::NoUpdateKey)?;
    let quote = quote_for(engine);
    let text = batch.iter().map(|row| {
        let set: Vec<_> = columns
            .iter()
            .zip(row)
            .enumerate()
            .filter(|(ix, _)| !key.contains(ix))
            .map(|(_, (column, value))| {
                let value = insert::value(engine, value.as_deref());
                format!("{} = {value}", quote(&column.name))
            })
            .collect();
        let found: Vec<_> = key
            .iter()
            .map(|&ix| condition(engine, &columns[ix].name, row[ix].as_deref()))
            .collect();
        format!(
            "update {} set {} where {};\n",
            table.name,
            set.join(", "),
            found.join(" and ")
        )
    });
    Ok(text.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns() -> Vec<Column> {
        ["tenant", "Note", "order", "total"]
            .map(|name| Column {
                name: name.into(),
                type_name: "text".into(),
            })
            .into()
    }

    fn key() -> Vec<String> {
        vec!["order".into(), "tenant".into()]
    }

    /// NULL in the key and in a value, a quote, a backslash and non-ASCII text.
    fn update(engine: Engine) -> String {
        let row = [Some("a'b"), Some(r"C:\ñ"), None, None];
        let row = row.map(|value| value.map(str::to_owned)).to_vec();
        to_update(engine, Some(("s", "My Table")), &key(), &columns(), &[row])
            .expect("the table has a key")
    }

    #[test]
    fn sets_the_other_columns_and_finds_the_row_by_the_whole_key() {
        assert_eq!(
            update(Engine::Postgres),
            "update s.\"My Table\" set \"Note\" = 'C:\\ñ', total = null \
             where \"order\" is null and tenant = 'a''b';\n"
        );
        assert_eq!(
            update(Engine::MySql),
            "update `s`.`My Table` set `Note` = 'C:\\\\ñ', `total` = null \
             where `order` is null and `tenant` = 'a''b';\n"
        );
        assert_eq!(
            update(Engine::SqlServer),
            "update [s].[My Table] set [Note] = N'C:\\ñ', [total] = null \
             where [order] is null and [tenant] = N'a''b';\n"
        );
    }

    #[test]
    fn refuses_rows_it_could_not_find_or_change() {
        let table = Some(("s", "t"));
        let cases = [
            (None, key(), columns()),
            (table, Vec::new(), columns()),
            // Part of the key was left out of the rows.
            (table, key(), columns()[..2].to_vec()),
            // Every column is part of the key: there is nothing to set.
            (table, vec!["tenant".into()], columns()[..1].to_vec()),
        ];
        for (table, key, columns) in cases {
            let written = to_update(Engine::Postgres, table, &key, &columns, &[]);
            assert!(matches!(written, Err(CoreError::NoUpdateKey)), "{key:?}");
        }
    }
}
