//! Builds the INSERT for a batch of records and maps a server error position back to
//! the record and column whose value caused it.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::quote;

use super::reader::Record;

#[derive(Debug)]
pub(super) struct Insert {
    pub sql: String,
    /// For each value: its first character's position (from 1), record and column.
    cells: Vec<(u32, usize, usize)>,
}

impl Insert {
    /// Values are sent as untyped literals, so the server converts each to its column's
    /// type and reports a failed conversion at that literal's position.
    pub fn new(
        engine: Engine,
        target: &str,
        columns: Option<&[String]>,
        records: &[Record],
    ) -> Self {
        let mut sql = format!("insert into {target}");
        if let Some(columns) = columns {
            let names: Vec<_> = columns.iter().map(|c| ident(engine, c)).collect();
            sql.push_str(&format!(" ({})", names.join(", ")));
        }
        sql.push_str(" values ");
        let mut length = sql.chars().count();
        let mut cells = Vec::new();
        for (row, record) in records.iter().enumerate() {
            push(&mut sql, &mut length, if row == 0 { "(" } else { ", (" });
            for (col, value) in record.fields.iter().enumerate() {
                if col > 0 {
                    push(&mut sql, &mut length, ", ");
                }
                cells.push((u32::try_from(length + 1).unwrap_or(u32::MAX), row, col));
                match value {
                    Some(text) => push(&mut sql, &mut length, &literal(engine, text)),
                    None => push(&mut sql, &mut length, "null"),
                }
            }
            push(&mut sql, &mut length, ")");
        }
        Self { sql, cells }
    }

    /// The record and column of the value at `position`, a 1-based character position
    /// as the server reports it.
    pub fn cell_at(&self, position: u32) -> Option<(usize, usize)> {
        self.cells
            .iter()
            .take_while(|(start, _, _)| *start <= position)
            .last()
            .map(|&(_, row, col)| (row, col))
    }
}

/// `name` as a statement for `engine` writes it.
pub(super) fn ident(engine: Engine, name: &str) -> Cow<'_, str> {
    match engine {
        Engine::SqlServer => quote::mssql_ident(name).into(),
        _ => quote::ident(name),
    }
}

/// `text` as an untyped literal, for the server to convert.
fn literal(engine: Engine, text: &str) -> String {
    match engine {
        Engine::SqlServer => quote::mssql_literal(text),
        _ => quote::literal(text),
    }
}

/// Appends `text`, keeping `length` in characters, the unit of server positions.
fn push(sql: &mut String, length: &mut usize, text: &str) {
    sql.push_str(text);
    *length += text.chars().count();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_point_at_values() {
        let records = [
            Record {
                line: 2,
                fields: vec![Some("1".into()), None],
            },
            Record {
                line: 3,
                fields: vec![Some("x".into()), Some("ñ".into())],
            },
        ];
        let columns = ["id".into(), "name".into()];
        let insert = Insert::new(Engine::Postgres, "t", Some(&columns), &records);
        assert_eq!(
            insert.sql,
            "insert into t (id, name) values ('1', null), ('x', 'ñ')"
        );
        let position = |needle: &str| u32::try_from(insert.sql.find(needle).unwrap() + 1).unwrap();
        assert_eq!(insert.cell_at(position("'x'")), Some((1, 0)));
        assert_eq!(insert.cell_at(position("null")), Some((0, 1)));
        assert_eq!(insert.cell_at(1), None);

        let tsql = Insert::new(Engine::SqlServer, "[t]", Some(&columns), &records);
        assert_eq!(
            tsql.sql,
            "insert into [t] ([id], [name]) values (N'1', null), (N'x', N'ñ')"
        );
    }
}
