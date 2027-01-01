//! Inserts batches of records into the target table and reports the rows the server
//! refuses.

use df_driver_api::{DriverError, Engine, ErrorKind, Session};

use super::exact::Columns;
use super::insert::{Insert, ident};
use super::mssql::{self, TypedColumns};
use super::mysql;
use super::reader::Record;
use super::{ImportReport, OnError, ProposedColumn, Rejection};
use crate::CoreError;
use crate::query::{
    TxState, begin_statement, release_statement, rollback_to_statement, savepoint_statement,
    state_after_failure,
};

const SAVEPOINT: &str = "df_import";

/// The table rows go into.
#[derive(Debug)]
pub(super) struct Target {
    pub engine: Engine,
    /// `schema.table`, quoted.
    pub name: String,
    schema: String,
    table: String,
    /// The columns the statements name; `None` leaves them to the table's order.
    columns: Option<Vec<String>>,
    /// SQL Server only: the type of each value, to find the rows it cannot convert.
    typed: TypedColumns,
    /// Not on SQLite: what each value has to be to be kept as it is.
    exact: Columns,
    /// Whether a rollback takes the rows back.
    pub has_transactions: bool,
    /// The import made the table, and a rollback leaves it there.
    pub stays: bool,
}

/// A value of a statement, as far as an error says which.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cell {
    pub row: Option<usize>,
    pub column: Option<usize>,
}

impl Target {
    pub fn new(engine: Engine, schema: &str, table: &str) -> Self {
        Self {
            engine,
            name: format!("{}.{}", ident(engine, schema), ident(engine, table)),
            schema: schema.to_owned(),
            table: table.to_owned(),
            columns: None,
            typed: TypedColumns::default(),
            exact: Columns::default(),
            has_transactions: true,
            stays: false,
        }
    }

    /// The table was just created with `proposed`.
    pub fn created(&mut self, proposed: Vec<ProposedColumn>) {
        if self.engine == Engine::SqlServer {
            self.typed = TypedColumns::proposed(&proposed);
        }
        if Columns::checks(self.engine) {
            self.exact = Columns::proposed(self.engine, &proposed);
        }
        self.columns = Some(proposed.into_iter().map(|c| c.name).collect());
    }

    /// The table was there: the file gives the columns `names`, or none. Then on SQL
    /// Server they are named here: without a list it asks a value of a `rowversion` too.
    pub async fn existing(
        &mut self,
        session: &mut dyn Session,
        names: Option<Vec<String>>,
    ) -> Result<(), CoreError> {
        if self.engine != Engine::SqlServer {
            if Columns::checks(self.engine) {
                let table = (self.schema.as_str(), self.table.as_str());
                self.exact = Columns::read(session, self.engine, table, names.as_deref()).await?;
            }
            self.columns = names;
            return Ok(());
        }
        self.typed =
            TypedColumns::read(session, &self.schema, &self.table, names.as_deref()).await?;
        self.exact = Columns::typed(self.engine, self.typed.types());
        self.columns = names.or_else(|| self.typed.names());
        Ok(())
    }

    /// Opens the transaction on MySQL and MariaDB, where creating a table ends one.
    pub async fn begin_after_ddl(&mut self, session: &mut dyn Session) -> Result<(), CoreError> {
        if self.engine.speaks_mysql() {
            let table = (self.schema.as_str(), self.table.as_str());
            self.has_transactions = mysql::has_transactions(session, self.engine, table).await?;
            session.execute(begin_statement(self.engine), 0).await?;
        }
        Ok(())
    }

    /// `record` as it is sent, or why its table would not keep it as it is.
    pub fn fit(&self, record: Record) -> Result<Record, Box<Rejection>> {
        self.exact.fit(record)
    }

    pub async fn insert(
        &self,
        session: &mut dyn Session,
        records: &[Record],
        on_error: OnError,
        report: &mut ImportReport,
    ) -> Result<(), CoreError> {
        if self.engine != Engine::SqlServer {
            return self.send(session, records, records, on_error, report).await;
        }
        // A value SQL Server cannot convert rolls the whole transaction back, so such
        // rows are found before they are sent.
        let values = self.typed.values(records);
        let unconvertible = self.typed.unconvertible(session, &values).await?;
        let mut bad = vec![false; records.len()];
        for (row, column) in unconvertible {
            let refused = self.typed.rejection(&records[row], column);
            if on_error == OnError::Abort {
                return Err(CoreError::ImportRejected(Box::new(refused)));
            }
            report.reject(refused);
            bad[row] = true;
        }
        let good = |all: &[Record]| -> Vec<Record> {
            let kept = all.iter().zip(&bad).filter(|(_, bad)| !**bad);
            kept.map(|(record, _)| record.clone()).collect()
        };
        let (records, values) = (good(records), good(&values));
        if !records.is_empty() {
            self.send(session, &records, &values, on_error, report)
                .await?;
        }
        Ok(())
    }

    /// Inserts `values`, the form `records` are sent in.
    async fn send(
        &self,
        session: &mut dyn Session,
        records: &[Record],
        values: &[Record],
        on_error: OnError,
        report: &mut ImportReport,
    ) -> Result<(), CoreError> {
        let statement = self.statement(values);
        match self.try_insert(session, &statement).await? {
            Attempt::Stored => {
                report.imported += records.len() as u64;
                return Ok(());
            }
            Attempt::RolledBack(err) => return Err(CoreError::RolledBackByServer(Box::new(err))),
            Attempt::Refused(err)
                if on_error == OnError::Abort && self.blamed(&statement, &err).row.is_some() =>
            {
                let refused = self.rejected(&statement, records, err);
                return Err(CoreError::ImportRejected(Box::new(refused)));
            }
            Attempt::Refused(_) => {}
        }
        // Not every error says which record it is about, such as a repeated key: one sent
        // alone does. The good ones are kept too.
        for (record, value) in records.iter().zip(values) {
            let single = self.statement(std::slice::from_ref(value));
            let rejected = |err| self.rejected(&single, std::slice::from_ref(record), err);
            match self.try_insert(session, &single).await? {
                Attempt::Stored => report.imported += 1,
                Attempt::Refused(err) if on_error == OnError::SkipAndReport => {
                    report.reject(rejected(err));
                }
                // Nothing is left to go on with, whatever the option says.
                Attempt::Refused(err) | Attempt::RolledBack(err) => {
                    return Err(CoreError::ImportRejected(Box::new(rejected(err))));
                }
            }
        }
        Ok(())
    }

    fn statement(&self, records: &[Record]) -> Insert {
        Insert::new(
            self.engine,
            &self.name,
            self.columns.as_deref(),
            records,
            &self.exact.written(),
        )
    }

    /// Runs `statement` under a savepoint. A server rejection is rolled back and
    /// returned; anything else, such as a lost connection, stops the import.
    async fn try_insert(
        &self,
        session: &mut dyn Session,
        statement: &Insert,
    ) -> Result<Attempt, CoreError> {
        let engine = self.engine;
        session
            .execute(&savepoint_statement(engine, SAVEPOINT), 0)
            .await?;
        match session.execute(&statement.sql, 0).await {
            Ok(_) => {
                if let Some(release) = release_statement(engine, SAVEPOINT) {
                    session.execute(&release, 0).await?;
                }
                Ok(Attempt::Stored)
            }
            Err(err) if err.kind == ErrorKind::Server => {
                // SQL Server ends some transactions by itself: then there is no
                // savepoint left, and what was inserted before is gone.
                if engine == Engine::SqlServer
                    && state_after_failure(session, engine).await != Some(TxState::InTransaction)
                {
                    return Ok(Attempt::RolledBack(err));
                }
                let undo = rollback_to_statement(engine, SAVEPOINT);
                match session.execute(&undo, 0).await {
                    Ok(_) => Ok(Attempt::Refused(err)),
                    // A deadlock on MySQL takes the savepoint with the transaction.
                    Err(gone) if gone.kind == ErrorKind::Server => Ok(Attempt::RolledBack(err)),
                    Err(lost) => Err(lost.into()),
                }
            }
            Err(err) => Err(err.into()),
        }
    }

    fn rejected(&self, statement: &Insert, records: &[Record], error: DriverError) -> Rejection {
        let Cell { row, column } = self.blamed(statement, &error);
        let record = &records[row.unwrap_or(0)];
        Rejection {
            line: record.line,
            column: column.map(|col| self.column_name(col)),
            value: column.and_then(|col| record.fields.get(col).cloned().flatten()),
            error,
        }
    }

    /// The value of `statement` that `error` is about.
    fn blamed(&self, statement: &Insert, error: &DriverError) -> Cell {
        let nothing = Cell {
            row: None,
            column: None,
        };
        if self.engine == Engine::SqlServer {
            let column = mssql::blamed_column(error, &self.typed);
            return Cell { column, ..nothing };
        }
        if self.engine.speaks_mysql() {
            return mysql::blamed(error, &self.exact).unwrap_or(nothing);
        }
        let cell = error.position.and_then(|p| statement.cell_at(p));
        cell.map_or(nothing, |(row, column)| Cell {
            row: Some(row),
            column: Some(column),
        })
    }

    fn column_name(&self, col: usize) -> String {
        let named = self.columns.as_ref().and_then(|c| c.get(col).cloned());
        named.unwrap_or_else(|| format!("column{}", col + 1))
    }
}

/// What became of one INSERT.
enum Attempt {
    Stored,
    /// The server refused it, and the transaction is as it was before it.
    Refused(DriverError),
    /// The server refused it and rolled the whole transaction back.
    RolledBack(DriverError),
}
