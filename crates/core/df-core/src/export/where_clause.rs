//! Writes rows held in memory as the conditions of a WHERE clause.

use df_driver_api::{Column, Engine, Row};

use super::insert;
use crate::grid::quoting::quote_for;

/// `name = 'value'`, or `name is null`, as nothing equals NULL.
pub(super) fn condition(engine: Engine, name: &str, value: Option<&str>) -> String {
    let name = quote_for(engine)(name);
    match value {
        Some(_) => format!("{name} = {}", insert::value(engine, value)),
        None => format!("{name} is null"),
    }
}

/// One line per row, every column of it, each line but the file's `first` led by `or`.
/// The line break goes before the `or`, so a batch need not know whether another follows.
pub(super) fn rows(
    out: &mut String,
    engine: Engine,
    columns: &[Column],
    batch: &[Row],
    first: bool,
) {
    for (ix, row) in batch.iter().enumerate() {
        if !first || ix > 0 {
            out.push_str("\nor ");
        }
        let conditions: Vec<_> = columns
            .iter()
            .zip(row)
            .map(|(column, value)| condition(engine, &column.name, value.as_deref()))
            .collect();
        out.push_str(&conditions.join(" and "));
    }
}

/// The last line's break, which no row writes.
pub(super) fn end(out: &mut Vec<u8>, wrote_rows: bool) {
    if wrote_rows {
        out.push(b'\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clause(engine: Engine) -> String {
        let columns = ["id", "Note"].map(|name| Column {
            name: name.into(),
            type_name: "text".into(),
        });
        let rows = [
            vec![Some("1".into()), None],
            vec![None, Some("it's\nñ \\".into())],
        ];
        let mut out = String::new();
        super::rows(&mut out, engine, &columns, &rows, true);
        out
    }

    #[test]
    fn matches_each_row_on_every_column() {
        assert_eq!(
            clause(Engine::Postgres),
            "id = '1' and \"Note\" is null\nor id is null and \"Note\" = 'it''s\nñ \\'"
        );
        assert_eq!(
            clause(Engine::MySql),
            "`id` = '1' and `Note` is null\nor `id` is null and `Note` = 'it''s\nñ \\\\'"
        );
        assert_eq!(
            clause(Engine::SqlServer),
            "[id] = N'1' and [Note] is null\nor [id] is null and [Note] = N'it''s\nñ \\'"
        );
    }
}
