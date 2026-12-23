//! The statements that submit a tab's pending changes. Identifiers are quoted as the
//! engine writes them and every value is a bound parameter, never part of the text.

use df_driver_api::Engine;

use super::edit::{Change, RowId, Value};
use super::quoting::{Quote, quote_for};

/// A statement ready to send: what the DML preview lists is exactly what is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dml {
    pub sql: String,
    /// Bound in order to `$1`, `$2`, ..., to `?1`, `?2`, ... on SQLite, or to each `?`
    /// on MySQL.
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
        Change::Insert { values } if values.is_empty() => match engine {
            // MySQL has no `default values`.
            Engine::MySql => format!("insert into {table} () values ()"),
            _ => format!("insert into {table} default values"),
        },
        Change::Insert { values } => {
            let columns: Vec<_> = values.iter().map(|(c, _)| (binder.quote)(c)).collect();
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

/// Writes the names and placeholders of one statement, and collects its values.
struct Binder {
    quote: Quote,
    /// What the engine writes before a placeholder's number.
    sigil: char,
    /// MySQL's placeholders take no number.
    numbered: bool,
    params: Vec<Value>,
}

impl Binder {
    fn new(engine: Engine) -> Self {
        let (sigil, numbered) = match engine {
            Engine::Sqlite => ('?', true),
            Engine::MySql => ('?', false),
            _ => ('$', true),
        };
        Self {
            quote: quote_for(engine),
            sigil,
            numbered,
            params: Vec::new(),
        }
    }

    fn bind(&mut self, value: &Value) -> String {
        self.params.push(value.clone());
        if self.numbered {
            format!("{}{}", self.sigil, self.params.len())
        } else {
            self.sigil.to_string()
        }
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
            .map(|(column, value)| format!("{} = {}", (self.quote)(column), self.bind(&value)))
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
    fn mysql_quotes_in_backticks_and_leaves_placeholders_unnumbered() {
        let id = row(&[("id", "7"), ("Part", "x")]);
        let update = Change::Update {
            row: id.clone(),
            set: vec![("order".into(), text("a")), ("qty".into(), None)],
        };
        let dml = statement(Engine::MySql, "`shop`.`t`", &update);
        assert_eq!(
            dml.sql,
            "update `shop`.`t` set `order` = ?, `qty` = ? where `id` = ? and `Part` = ?"
        );
        assert_eq!(dml.params, [text("a"), None, text("7"), text("x")]);

        let dml = statement(Engine::MySql, "`shop`.`t`", &Change::Delete { row: id });
        assert_eq!(
            dml.sql,
            "delete from `shop`.`t` where `id` = ? and `Part` = ?"
        );
        assert_eq!(dml.params, [text("7"), text("x")]);
    }

    #[test]
    fn mysql_inserts_bind_every_value_or_take_the_defaults() {
        let insert = Change::Insert {
            values: vec![("id".into(), text("4")), ("label".into(), text("four"))],
        };
        let dml = statement(Engine::MySql, "`t`", &insert);
        assert_eq!(dml.sql, "insert into `t` (`id`, `label`) values (?, ?)");

        let empty = Change::Insert { values: Vec::new() };
        let dml = statement(Engine::MySql, "`t`", &empty);
        assert_eq!(dml.sql, "insert into `t` () values ()");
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
