//! The statements that submit a tab's pending changes. Identifiers are quoted as the
//! engine writes them and every value is a bound parameter, never part of the text.

use df_driver_api::{ColumnInfo, Engine, Param};

use super::bytes;
use super::edit::{Change, RowId, Value};
use super::quoting::{PHYSLOC, Quote, quote_for};
use crate::CoreError;

/// A statement ready to send: what the DML preview lists is exactly what is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dml {
    pub sql: String,
    /// Bound in order to `$1`, `$2`, ..., to `?1`, `?2`, ... on SQLite, or to each `?`
    /// on MySQL and SQL Server.
    pub params: Vec<Option<Param>>,
}

impl Dml {
    /// `select {list}` from the one row of `table` (already quoted, made of `columns`) that
    /// `row` names. Refuses a key of a byte column that does not spell bytes.
    pub(crate) fn select_row(
        engine: Engine,
        list: &str,
        table: &str,
        columns: &[ColumnInfo],
        row: &RowId,
    ) -> Result<Self, CoreError> {
        for (column, value) in &row.0 {
            let holds_bytes = bytes::byte_type(engine, columns, column).is_some();
            if holds_bytes && bytes::from_shown(value).is_none() {
                return Err(CoreError::InvalidHex(column.clone()));
            }
        }
        let mut binder = Binder::new(engine, columns);
        let filter = binder.row_filter(row);
        Ok(Self {
            sql: format!("select {list} from {table} where {filter}"),
            params: binder.params,
        })
    }
}

/// The statement for `change` on `table`, which is already quoted and made of `columns`.
pub(super) fn statement(
    engine: Engine,
    table: &str,
    columns: &[ColumnInfo],
    change: &Change,
) -> Dml {
    let mut binder = Binder::new(engine, columns);
    let sql = match change {
        Change::Update { row, set } => {
            let set = binder.assignments(set);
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
            let placeholders: Vec<_> = values.iter().map(|(c, v)| binder.bind(c, v)).collect();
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
struct Binder<'c> {
    engine: Engine,
    /// Their types say which values are bytes.
    columns: &'c [ColumnInfo],
    quote: Quote,
    /// What the engine writes before a placeholder's number.
    sigil: char,
    /// MySQL's placeholders take no number, and SQL Server's driver numbers them.
    numbered: bool,
    params: Vec<Option<Param>>,
}

impl<'c> Binder<'c> {
    fn new(engine: Engine, columns: &'c [ColumnInfo]) -> Self {
        let (sigil, numbered) = match engine {
            Engine::Sqlite => ('?', true),
            Engine::MySql | Engine::SqlServer => ('?', false),
            _ => ('$', true),
        };
        Self {
            engine,
            columns,
            quote: quote_for(engine),
            sigil,
            numbered,
            params: Vec::new(),
        }
    }

    // A byte column's text is checked before it gets here (`check_bytes` for a change,
    // `select_row` for a key), so the `expect` cannot fail; binding it as text instead
    // would store the characters.
    #[allow(clippy::expect_used)]
    fn bind(&mut self, column: &str, value: &Value) -> String {
        let holds_bytes = bytes::byte_type(self.engine, self.columns, column).is_some();
        let param = value.as_ref().map(|text| {
            if holds_bytes {
                Param::Bytes(bytes::from_shown(text).expect("checked `0x` hex"))
            } else {
                Param::Text(text.clone())
            }
        });
        self.params.push(param);
        if self.numbered {
            format!("{}{}", self.sigil, self.params.len())
        } else {
            self.sigil.to_string()
        }
    }

    /// The condition that finds the row `row` names.
    fn row_filter(&mut self, row: &RowId) -> String {
        row.0
            .iter()
            .map(|(column, value)| {
                let mut placeholder = self.bind(column, &Some(value.clone()));
                // MySQL finds no row by comparing a BIT column with bytes: they have to
                // be read as the number they spell, all 64 bits of it.
                if bytes::byte_type(self.engine, self.columns, column) == Some("bit") {
                    placeholder = format!("cast(conv(hex({placeholder}), 16, 10) as unsigned)");
                }
                if self.engine == Engine::SqlServer && column == PHYSLOC {
                    return format!("{PHYSLOC} = convert(binary(8), {placeholder}, 1)");
                }
                format!("{} = {placeholder}", (self.quote)(column))
            })
            .collect::<Vec<_>>()
            .join(" and ")
    }

    /// The assignments of an update.
    fn assignments(&mut self, set: &[(String, Value)]) -> String {
        set.iter()
            .map(|(column, value)| {
                format!("{} = {}", (self.quote)(column), self.bind(column, value))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::edit::RowId;

    fn text(value: &str) -> Value {
        Some(value.to_owned())
    }

    fn param(value: &str) -> Option<Param> {
        Some(Param::Text(value.to_owned()))
    }

    fn columns(declared: &[(&str, &str)]) -> Vec<ColumnInfo> {
        declared
            .iter()
            .map(|&(name, type_name)| ColumnInfo {
                name: name.into(),
                type_name: type_name.into(),
                nullable: true,
                enum_labels: Vec::new(),
            })
            .collect()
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
        let dml = statement(Engine::Postgres, "catalog.t", &[], &change);
        assert_eq!(
            dml.sql,
            "update catalog.t set label = $1, qty = $2 where id = $3 and \"Part\" = $4"
        );
        assert_eq!(dml.params, [param("it's"), None, param("1"), param("x")]);
    }

    #[test]
    fn inserts_and_deletes_bind_every_value() {
        let insert = Change::Insert {
            values: vec![("id".into(), text("4")), ("label".into(), text("four"))],
        };
        let dml = statement(Engine::Postgres, "t", &[], &insert);
        assert_eq!(dml.sql, "insert into t (id, label) values ($1, $2)");
        assert_eq!(dml.params, [param("4"), param("four")]);

        let delete = Change::Delete {
            row: row(&[("ctid", "(0,1)")]),
        };
        let dml = statement(Engine::Postgres, "t", &[], &delete);
        assert_eq!(dml.sql, "delete from t where ctid = $1");
        assert_eq!(dml.params, [param("(0,1)")]);
    }

    #[test]
    fn a_row_without_values_takes_the_defaults() {
        let dml = statement(
            Engine::Postgres,
            "t",
            &[],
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
        let dml = statement(Engine::MySql, "`shop`.`t`", &[], &update);
        assert_eq!(
            dml.sql,
            "update `shop`.`t` set `order` = ?, `qty` = ? where `id` = ? and `Part` = ?"
        );
        assert_eq!(dml.params, [param("a"), None, param("7"), param("x")]);

        let dml = statement(
            Engine::MySql,
            "`shop`.`t`",
            &[],
            &Change::Delete { row: id },
        );
        assert_eq!(
            dml.sql,
            "delete from `shop`.`t` where `id` = ? and `Part` = ?"
        );
        assert_eq!(dml.params, [param("7"), param("x")]);
    }

    #[test]
    fn mysql_inserts_bind_every_value_or_take_the_defaults() {
        let insert = Change::Insert {
            values: vec![("id".into(), text("4")), ("label".into(), text("four"))],
        };
        let dml = statement(Engine::MySql, "`t`", &[], &insert);
        assert_eq!(dml.sql, "insert into `t` (`id`, `label`) values (?, ?)");

        let empty = Change::Insert { values: Vec::new() };
        let dml = statement(Engine::MySql, "`t`", &[], &empty);
        assert_eq!(dml.sql, "insert into `t` () values ()");
    }

    #[test]
    fn sql_server_quotes_in_brackets_and_leaves_numbering_to_the_driver() {
        let update = Change::Update {
            row: row(&[("id", "7"), ("a]b", "x")]),
            set: vec![("order".into(), text("a")), ("qty".into(), None)],
        };
        let dml = statement(Engine::SqlServer, "[dbo].[t]", &[], &update);
        assert_eq!(
            dml.sql,
            "update [dbo].[t] set [order] = ?, [qty] = ? where [id] = ? and [a]]b] = ?"
        );
        assert_eq!(dml.params, [param("a"), None, param("7"), param("x")]);

        let empty = Change::Insert { values: Vec::new() };
        let dml = statement(Engine::SqlServer, "[t]", &[], &empty);
        assert_eq!(dml.sql, "insert into [t] default values");
    }

    #[test]
    fn sql_server_finds_a_keyless_row_by_its_location_as_bytes() {
        let delete = Change::Delete {
            row: row(&[(PHYSLOC, "0x2001000001000000")]),
        };
        let dml = statement(Engine::SqlServer, "[t]", &[], &delete);
        assert_eq!(
            dml.sql,
            "delete from [t] where %%physloc%% = convert(binary(8), ?, 1)"
        );
        assert_eq!(dml.params, [param("0x2001000001000000")]);
    }

    #[test]
    fn sqlite_numbers_its_placeholders_with_a_question_mark() {
        let change = Change::Update {
            row: row(&[("rowid", "1")]),
            set: vec![("qty".into(), text("99"))],
        };
        let dml = statement(Engine::Sqlite, "main.t", &[], &change);
        assert_eq!(dml.sql, "update main.t set qty = ?1 where rowid = ?2");
    }

    #[test]
    fn byte_columns_bind_the_bytes_of_their_hex_and_the_rest_bind_text() {
        let change = Change::Update {
            row: row(&[("id", "0x00FF")]),
            set: vec![
                ("data".into(), text("0x41")),
                ("empty".into(), text("0x")),
                ("cleared".into(), None),
                ("label".into(), text("0x41")),
            ],
        };
        let columns = columns(&[
            ("id", "bit(16)"),
            ("data", "varbinary(8)"),
            ("empty", "blob"),
            ("cleared", "binary(4)"),
            ("label", "text"),
        ]);
        let dml = statement(Engine::MySql, "`t`", &columns, &change);
        assert_eq!(
            dml.sql,
            "update `t` set `data` = ?, `empty` = ?, `cleared` = ?, `label` = ? \
             where `id` = cast(conv(hex(?), 16, 10) as unsigned)"
        );
        let bytes = |b: &[u8]| Some(Param::Bytes(b.to_vec()));
        assert_eq!(
            dml.params,
            [
                bytes(&[0x41]),
                bytes(&[]),
                None,
                param("0x41"),
                bytes(&[0x00, 0xFF]),
            ]
        );
    }
}
