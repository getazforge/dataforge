//! The statements that submit a tab's pending changes. Identifiers are quoted as the
//! engine writes them and every value is a bound parameter, never part of the text;
//! only an expression the user typed as SQL is.

use df_driver_api::{ColumnInfo, Engine, Param};
use df_sql::Dialect;

use super::bytes;
use super::documents;
use super::edit::{Change, RowId, Seen, Staged, Value};
use super::quoting::{PHYSLOC, Quote, quote_for};
use crate::CoreError;
use crate::schema::dialect;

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
    if engine == Engine::MongoDb {
        return Dml {
            sql: documents::statement(table, columns, change),
            params: Vec::new(),
        };
    }
    let mut binder = Binder::new(engine, columns);
    let sql = match change {
        Change::Update { row, set, seen } => {
            let set = binder.assignments(set);
            let filter = binder.change_filter(row, seen);
            format!("update {table} set {set} where {filter}")
        }
        Change::Insert { values } if values.is_empty() => match engine {
            // MySQL has no `default values`.
            Engine::MySql | Engine::MariaDb => format!("insert into {table} () values ()"),
            _ => format!("insert into {table} default values"),
        },
        Change::Insert { values } => {
            let columns: Vec<_> = values.iter().map(|(c, _)| (binder.quote)(c)).collect();
            let placeholders: Vec<_> = values.iter().map(|(c, v)| binder.written(c, v)).collect();
            format!(
                "insert into {table} ({}) values ({})",
                columns.join(", "),
                placeholders.join(", ")
            )
        }
        Change::Delete { row, seen } => {
            let filter = binder.change_filter(row, seen);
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
    dialect: Dialect,
    params: Vec<Option<Param>>,
}

impl<'c> Binder<'c> {
    fn new(engine: Engine, columns: &'c [ColumnInfo]) -> Self {
        Self {
            engine,
            columns,
            quote: quote_for(engine),
            // Only the SQL engines edit rows with statements.
            dialect: dialect::of(engine).unwrap_or(Dialect::Postgres),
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
        df_sql::placeholder(self.dialect, self.params.len())
    }

    /// What sets `column` to `value`: a placeholder, or the SQL it stands for.
    fn written(&mut self, column: &str, value: &Staged) -> String {
        match value.sql() {
            Some(sql) => sql.to_owned(),
            None => match self.blob(column, value.value()) {
                Some(bytes) => {
                    self.params.push(Some(Param::Bytes(bytes)));
                    df_sql::placeholder(self.dialect, self.params.len())
                }
                None => self.bind(column, value.value()),
            },
        }
    }

    /// The bytes that `value` spells for a blob column of SQLite, which would store its text
    /// as it is.
    fn blob(&self, column: &str, value: &Value) -> Option<Vec<u8>> {
        let type_name = self
            .type_of(column)
            .filter(|_| self.engine == Engine::Sqlite)?;
        let binary = bytes::is_binary(self.engine, type_name);
        bytes::of_cell(self.engine, type_name, value.as_deref().filter(|_| binary)?)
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

    /// [`Self::row_filter`], and for a keyless row the values it showed, NULL included.
    fn change_filter(&mut self, row: &RowId, seen: &Seen) -> String {
        let mut filter = self.row_filter(row);
        for (column, value) in seen {
            filter.push_str(" and ");
            filter.push_str(&self.still_holds(column, value));
        }
        filter
    }

    /// The null-safe test that `column` holds `value`.
    fn still_holds(&mut self, column: &str, value: &Value) -> String {
        let name = (self.quote)(column).into_owned();
        match self.engine {
            Engine::SqlServer => {
                // `is not distinct from` needs SQL Server 2022; this runs on any.
                let mut equal = self.bind(column, value);
                // Its text for `datetime` depends on the login's language unless a
                // style says how to read it.
                if matches!(self.type_of(column), Some("datetime" | "smalldatetime")) {
                    equal = format!("convert(datetime, {equal}, 121)");
                }
                let null = self.bind(column, value);
                format!("({name} = {equal} or ({name} is null and {null} is null))")
            }
            Engine::Sqlite => {
                let placeholder = self.bind(column, value);
                // Values are typed one by one and shown as text, so they are compared as
                // text; a blob is shown as its literal, which `quote` writes.
                if value.as_deref().is_some_and(|v| v.starts_with("X'")) {
                    format!("(quote({name}) is {placeholder} or {name} is {placeholder})")
                } else {
                    format!("cast({name} as text) is {placeholder}")
                }
            }
            _ => format!("{name} is not distinct from {}", self.bind(column, value)),
        }
    }

    fn type_of(&self, column: &str) -> Option<&str> {
        let info = self.columns.iter().find(|c| c.name == column)?;
        Some(info.type_name.as_str())
    }

    /// The assignments of an update.
    fn assignments(&mut self, set: &[(String, Staged)]) -> String {
        set.iter()
            .map(|(column, value)| {
                format!("{} = {}", (self.quote)(column), self.written(column, value))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests;
