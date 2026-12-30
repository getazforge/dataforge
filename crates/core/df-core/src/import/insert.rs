//! Builds the INSERT for a batch of records and maps a server error position back to
//! the record and column whose value caused it.

use std::borrow::Cow;

use df_driver_api::Engine;

use super::reader::Record;
use crate::grid::quoting::{literal, quote_for};
use crate::transfer::Class;

/// Bytes of values that close an INSERT early, well under what a server takes at once.
pub(crate) const STATEMENT_BYTES: usize = 1 << 20;

/// How the text of a column's values is written into a statement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Written {
    /// An untyped literal, which the server converts to its column's type.
    #[default]
    Literal,
    /// Pairs of hex digits, the bytes themselves.
    Bytes,
    /// Digits for a `bit` column, which would take a quoted text for its bytes.
    Number,
}

impl Written {
    /// For values read from a column of `type_name` on `engine`.
    pub(crate) fn of(engine: Engine, type_name: &str) -> Self {
        match Class::of(engine, type_name) {
            Class::Binary => Self::Bytes,
            Class::Bool | Class::Bits => Self::Number,
            _ => Self::Literal,
        }
    }

    fn write(self, engine: Engine, text: &str) -> String {
        match self {
            // PostgreSQL takes no number for a boolean.
            Self::Number
                if engine != Engine::Postgres
                    && !text.is_empty()
                    && text.bytes().all(|b| b.is_ascii_digit()) =>
            {
                text.to_owned()
            }
            Self::Bytes if text.bytes().all(|b| b.is_ascii_hexdigit()) => match engine {
                Engine::Postgres => format!("'\\x{text}'"),
                Engine::SqlServer => format!("0x{text}"),
                _ => format!("X'{text}'"),
            },
            _ => literal(engine, text),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Insert {
    pub sql: String,
    /// For each value: its first character's position (from 1), record and column.
    cells: Vec<(u32, usize, usize)>,
}

impl Insert {
    /// Values are sent as untyped literals, so the server converts each to its column's
    /// type and reports a failed conversion at that literal's position. `written` says
    /// which columns are written otherwise; those past its end are literals.
    pub fn new(
        engine: Engine,
        target: &str,
        columns: Option<&[String]>,
        records: &[Record],
        written: &[Written],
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
                    Some(text) => {
                        let written = written.get(col).copied().unwrap_or_default();
                        push(&mut sql, &mut length, &written.write(engine, text));
                    }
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
    quote_for(engine)(name)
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
    fn writes_bytes_and_bits_as_each_engine_takes_them() {
        let written = |written: Written, engine, text| written.write(engine, text);
        assert_eq!(
            written(Written::Bytes, Engine::Postgres, "0aff"),
            r"'\x0aff'"
        );
        assert_eq!(written(Written::Bytes, Engine::MySql, "0AFF"), "X'0AFF'");
        assert_eq!(written(Written::Bytes, Engine::SqlServer, "0AFF"), "0x0AFF");
        assert_eq!(written(Written::Number, Engine::MySql, "1"), "1");
        assert_eq!(written(Written::Number, Engine::Postgres, "1"), "'1'");
        // What is not the digits it should be is quoted, never read as SQL.
        assert_eq!(written(Written::Number, Engine::MySql, "1)"), "'1)'");
        assert_eq!(written(Written::Bytes, Engine::MySql, "'"), "''''");
    }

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
        let insert = Insert::new(Engine::Postgres, "t", Some(&columns), &records, &[]);
        assert_eq!(
            insert.sql,
            "insert into t (id, name) values ('1', null), ('x', 'ñ')"
        );
        let position = |needle: &str| u32::try_from(insert.sql.find(needle).unwrap() + 1).unwrap();
        assert_eq!(insert.cell_at(position("'x'")), Some((1, 0)));
        assert_eq!(insert.cell_at(position("null")), Some((0, 1)));
        assert_eq!(insert.cell_at(1), None);

        let tsql = Insert::new(Engine::SqlServer, "[t]", Some(&columns), &records, &[]);
        assert_eq!(
            tsql.sql,
            "insert into [t] ([id], [name]) values (N'1', null), (N'x', N'ñ')"
        );
    }
}
