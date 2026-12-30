//! Inserts batches of records into the target table and reports the rows the server
//! refuses.

use df_driver_api::{DriverError, Engine, ErrorKind, Session};

use super::insert::{Insert, ident};
use super::mssql::{self, TypedColumns};
use super::reader::Record;
use super::{ImportReport, OnError, ProposedColumn, Rejection};
use crate::CoreError;
use crate::query::{
    TxState, release_statement, rollback_to_statement, savepoint_statement, state_after_failure,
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
        }
    }

    /// The table was just created with `proposed`.
    pub fn created(&mut self, proposed: Vec<ProposedColumn>) {
        if self.engine == Engine::SqlServer {
            self.typed = TypedColumns::proposed(&proposed);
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
            self.columns = names;
            return Ok(());
        }
        self.typed =
            TypedColumns::read(session, &self.schema, &self.table, names.as_deref()).await?;
        self.columns = names.or_else(|| self.typed.names());
        Ok(())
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
            report.rejected.push(refused);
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
            Attempt::Refused(err) if on_error == OnError::Abort && blames(&statement, &err) => {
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
                    report.rejected.push(rejected(err));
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
            &[],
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
                session
                    .execute(&rollback_to_statement(engine, SAVEPOINT), 0)
                    .await?;
                Ok(Attempt::Refused(err))
            }
            Err(err) => Err(err.into()),
        }
    }

    fn rejected(&self, statement: &Insert, records: &[Record], error: DriverError) -> Rejection {
        let cell = error.position.and_then(|p| statement.cell_at(p));
        let row = cell.map_or(0, |(row, _)| row);
        let column = match self.engine {
            Engine::SqlServer => mssql::blamed_column(&error, &self.typed),
            _ => cell.map(|(_, col)| col),
        };
        let record = &records[row];
        Rejection {
            line: record.line,
            column: column.map(|col| self.column_name(col)),
            value: column.and_then(|col| record.fields.get(col).cloned().flatten()),
            error,
        }
    }

    fn column_name(&self, col: usize) -> String {
        let named = self.columns.as_ref().and_then(|c| c.get(col).cloned());
        named.unwrap_or_else(|| format!("column{}", col + 1))
    }
}

/// Whether `error` points at one of the values.
fn blames(statement: &Insert, error: &DriverError) -> bool {
    let cell = error.position.and_then(|p| statement.cell_at(p));
    cell.is_some()
}

/// What became of one INSERT.
enum Attempt {
    Stored,
    /// The server refused it, and the transaction is as it was before it.
    Refused(DriverError),
    /// The server refused it and rolled the whole transaction back.
    RolledBack(DriverError),
}
