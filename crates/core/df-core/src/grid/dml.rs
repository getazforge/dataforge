//! The statements that submit a tab's pending changes. Identifiers are quoted with
//! `df_sql::quote` and every value is a bound parameter, never part of the text.

use df_driver_api::Engine;
use df_sql::quote;

use super::edit::{Change, RowId, Value};

/// A statement ready to send: what the DML preview lists is exactly what is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dml {
    pub sql: String,
    /// Bound in order to `$1`, `$2`, ..., or `?1`, `?2`, ... on SQLite.
    pub params: Vec<Value>,
}

impl Dml {
    /// `select {list}` from the one row of `table` (already quoted) that `row` names.
    pub(crate) fn select_row(engine: Engine, list: &str, table: &str, row: &RowId) -> Self {
        let mut binder = Binder::new(engine);
        let filter = binder.row_filter(row);
        Self {
            sql: format!("select {list} from {table} where {filter}"),
            params: binder.params,
        }
    }
}

/// The statement for `change` on `table`, which is already quoted.
pub(super) fn statement(engine: Engine, table: &str, change: &Change) -> Dml {
    let mut binder = Binder::new(engine);
    let sql = match change {
        Change::Update { row, set } => {
            let set = binder.pairs(set.iter().map(|(c, v)| (c, v.clone())), ", ");
            let filter = binder.row_filter(row);
            format!("update {table} set {set} where {filter}")
        }
        Change::Insert { values } if values.is_empty() => {
            format!("insert into {table} default values")
        }
        Change::Insert { values } => {
            let columns: Vec<_> = values.iter().map(|(c, _)| quote::ident(c)).collect();
            let placeholders: Vec<_> = values.iter().map(|(_, v)| binder.bind(v)).collect();
            format!(
                "insert into {table} ({}) values ({})",
                columns.join(", "),
                placeholders.join(", ")
            )
        }
        Change::Delete { row } => {
            let filter = binder.row_filter(row);
            format!("delete from {table} where {filter}")
        }
    };
    Dml {
        sql,
        params: binder.params,
    }
}

/// Numbers placeholders in the order values are bound.
struct Binder {
    /// What the engine writes before a placeholder's number.
    sigil: char,
    params: Vec<Value>,
}

impl Binder {
    fn new(engine: Engine) -> Self {
        let sigil = match engine {
            Engine::Sqlite => '?',
            _ => '$',
        };
        Self {
            sigil,
            params: Vec::new(),
        }
    }

    fn bind(&mut self, value: &Value) -> String {
        self.params.push(value.clone());
        format!("{}{}", self.sigil, self.params.len())
    }

    /// The condition that finds the row `row` names.
    fn row_filter(&mut self, row: &RowId) -> String {
        let pairs = row.0.iter().map(|(c, v)| (c, Some(v.clone())));
        self.pairs(pairs, " and ")
    }

    /// `column = placeholder` for each pair, joined by `separator`.
    fn pairs<'a>(
        &mut self,
        pairs: impl Iterator<Item = (&'a String, Value)>,
        separator: &str,
    ) -> String {
        pairs
            .map(|(column, value)| format!("{} = {}", quote::ident(column), self.bind(&value)))
            .collect::<Vec<_>>()
            .join(separator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::edit::RowId;

    fn text(value: &str) -> Value {
        Some(value.to_owned())
    }

    fn row(pairs: &[(&str, &str)]) -> RowId {
        RowId(
            pairs
                .iter()
                .map(|(c, v)| ((*c).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn an_update_sets_values_and_finds_the_row_by_its_id() {
        let change = Change::Update {
            row: row(&[("id", "1"), ("Part", "x")]),
            set: vec![("label".into(), text("it's")), ("qty".into(), None)],
        };
        let dml = statement(Engine::Postgres, "catalog.t", &change);
        assert_eq!(
            dml.sql,
            "update catalog.t set label = $1, qty = $2 where id = $3 and \"Part\" = $4"
        );
        assert_eq!(dml.params, [text("it's"), None, text("1"), text("x")]);
    }

    #[test]
    fn inserts_and_deletes_bind_every_value() {
        let insert = Change::Insert {
            values: vec![("id".into(), text("4")), ("label".into(), text("four"))],
        };
        let dml = statement(Engine::Postgres, "t", &insert);
        assert_eq!(dml.sql, "insert into t (id, label) values ($1, $2)");
        assert_eq!(dml.params, [text("4"), text("four")]);

        let delete = Change::Delete {
            row: row(&[("ctid", "(0,1)")]),
        };
        let dml = statement(Engine::Postgres, "t", &delete);
        assert_eq!(dml.sql, "delete from t where ctid = $1");
        assert_eq!(dml.params, [text("(0,1)")]);
    }

    #[test]
    fn a_row_without_values_takes_the_defaults() {
        let dml = statement(
            Engine::Postgres,
            "t",
            &Change::Insert { values: Vec::new() },
        );
        assert_eq!(dml.sql, "insert into t default values");
    }

    #[test]
    fn sqlite_numbers_its_placeholders_with_a_question_mark() {
        let change = Change::Update {
            row: row(&[("rowid", "1")]),
            set: vec![("qty".into(), text("99"))],
        };
        let dml = statement(Engine::Sqlite, "main.t", &change);
        assert_eq!(dml.sql, "update main.t set qty = ?1 where rowid = ?2");
    }
}
