//! Running a statement whose rows go to the caller as they are read, for one that shows
//! them without a grid, and running only what reads.

use std::time::Instant;

use df_driver_api::{Column, DriverError, Engine, ErrorKind, ExecOutcome, Row, RowSet, RowStream};

use super::statements::may_write;
use super::tab::QueryTab;
use super::transaction::effect_of;
use crate::CoreError;
use crate::ai::{self, AiError};

/// The most rows of a result that has to be held whole, as the driver cannot stream it.
pub const HELD_ROWS: usize = 10_000;

/// What starts a statement that returns rows.
const READS: [&str; 4] = ["select", "with", "values", "table"];
/// What starts one that returns rows with a `returning`.
const WRITES: [&str; 5] = ["insert", "update", "delete", "replace", "merge"];

/// What a statement did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Streamed {
    /// The caller was given `read` rows; `cut` when the result has more than [`HELD_ROWS`]
    /// and could not be streamed.
    Rows { read: u64, cut: bool },
    /// It returns no rows, and changed this many.
    Changed(u64),
}

impl Streamed {
    fn rows(&self) -> u64 {
        match self {
            Self::Rows { read, .. } => *read,
            Self::Changed(rows) => *rows,
        }
    }
}

/// Why `sql`, one statement, is not surely a read: it may write, or it is not one the
/// guard of the MCP server lets through.
pub fn check_read(engine: Engine, sql: &str) -> Result<(), AiError> {
    if may_write(engine, sql) {
        return Err(AiError::Refused("only statements that read are allowed"));
    }
    match engine {
        // The guard is for SQL.
        Engine::MongoDb | Engine::Redis => Ok(()),
        _ => ai::guard::statement(engine, sql).map(drop),
    }
}

impl QueryTab {
    /// Makes the server keep what runs from now on from writing, where it can. What the
    /// session did is rolled back when it closes.
    pub async fn start_reading(&mut self) -> Result<(), CoreError> {
        ai::read::start_reading(&mut *self.session, self.engine).await?;
        // The server's remarks on that are not about the user's statements.
        self.session.take_notices();
        Ok(())
    }

    /// [`Self::stream_statement`] for one that only reads, after [`Self::start_reading`].
    pub async fn stream_read(
        &mut self,
        sql: &str,
        rows: impl AsyncFnOnce(&mut dyn RowStream) -> Result<u64, CoreError>,
    ) -> Result<Streamed, AiError> {
        check_read(self.engine, sql)?;
        ai::read::check_on_server(&mut *self.session, self.engine, sql).await?;
        Ok(self.stream_statement(sql, rows).await?)
    }

    /// Runs `sql` as one statement and gives its rows to `rows`, which returns how many it
    /// read. When `rows` itself fails the statement is left where it was, and the tab is
    /// not to be used again.
    pub async fn stream_statement(
        &mut self,
        sql: &str,
        rows: impl AsyncFnOnce(&mut dyn RowStream) -> Result<u64, CoreError>,
    ) -> Result<Streamed, CoreError> {
        let statement = df_sql::Statement {
            span: 0..sql.len(),
            text: sql,
        };
        self.check_writable(&statement)?;
        let started = Instant::now();
        let outcome = match self.ready_for(effect_of(self.engine, &statement)).await {
            Ok(()) => self.stream(&statement, rows).await,
            Err(err) => Err(err.into()),
        };
        let outcome = match outcome {
            Ok(streamed) => Ok(streamed),
            Err(CoreError::Driver(err)) => Err(*err),
            Err(of_the_caller) => return Err(of_the_caller),
        };
        self.settle(&statement, started, 0, outcome, Streamed::rows)
            .await
    }

    async fn stream(
        &mut self,
        statement: &df_sql::Statement<'_>,
        rows: impl AsyncFnOnce(&mut dyn RowStream) -> Result<u64, CoreError>,
    ) -> Result<Streamed, CoreError> {
        if can_scan(self.engine, statement) {
            match self.session.scan(statement.text).await {
                Ok(mut stream) => {
                    let read = rows(stream.as_mut()).await?;
                    return Ok(Streamed::Rows { read, cut: false });
                }
                // It returns no rows, and has not been run.
                Err(err) if err.kind == ErrorKind::Unsupported => {}
                Err(err) => return Err(err.into()),
            }
        }
        match self.session.execute(statement.text, HELD_ROWS).await? {
            ExecOutcome::Rows(set) => {
                let cut = set.has_more;
                let read = rows(&mut Held(set)).await?;
                Ok(Streamed::Rows { read, cut })
            }
            ExecOutcome::Command { rows_affected } => Ok(Streamed::Changed(rows_affected)),
        }
    }
}

/// Whether `statement` can be tried as a scan: one that turns out to return no rows is
/// then run again, so it must not have run.
fn can_scan(engine: Engine, statement: &df_sql::Statement<'_>) -> bool {
    let first = statement.first_keyword();
    let starts = |words: &[&str]| first.as_deref().is_some_and(|first| words.contains(&first));
    let reads = starts(&READS) || statement.text.starts_with('(');
    match engine {
        Engine::MongoDb | Engine::Redis => false,
        // Its driver only knows whether there are rows once the statement has run.
        Engine::SqlServer => reads && !may_write(engine, statement.text),
        _ => reads || starts(&WRITES),
    }
}

/// Rows that are already here, as a stream.
struct Held(RowSet);

#[async_trait::async_trait]
impl RowStream for Held {
    fn columns(&self) -> &[Column] {
        &self.0.columns
    }

    async fn next_batch(&mut self, max: usize) -> Result<Vec<Row>, DriverError> {
        let rows = &mut self.0.rows;
        Ok(rows.drain(..max.min(rows.len())).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_passes_both_checks() {
        for (engine, sql) in [
            (Engine::Postgres, "select 1"),
            (Engine::MySql, "show tables"),
            (Engine::Sqlite, "(select 1)"),
            (Engine::SqlServer, "with a as (select 1 x) select x from a"),
            (Engine::MongoDb, "db.a.find()"),
        ] {
            assert!(check_read(engine, sql).is_ok(), "{engine}: {sql}");
        }
        for (engine, sql) in [
            // The server would refuse it, but only once it is sent.
            (
                Engine::Postgres,
                "with a as (delete from t returning *) select * from a",
            ),
            // Each of these would let the next statement write.
            (Engine::Postgres, "set default_transaction_read_only = off"),
            (Engine::Postgres, "begin read write"),
            (Engine::Postgres, "commit"),
            (Engine::SqlServer, "select next value for s"),
            (Engine::MongoDb, "db.a.drop()"),
            (Engine::Redis, "get a"),
        ] {
            assert!(check_read(engine, sql).is_err(), "{engine}: {sql}");
        }
    }

    #[test]
    fn nothing_that_ran_is_run_again() {
        let scans = |engine, text: &str| {
            let span = 0..text.len();
            can_scan(engine, &df_sql::Statement { span, text })
        };
        let returning = "insert into t values (1) returning id";
        assert!(scans(Engine::Postgres, returning));
        assert!(scans(Engine::SqlServer, "select 1"));
        for sql in [
            "insert into t output inserted.a values (1)",
            "select * into u from t",
            "with a as (select 1 x) delete from t",
            "begin transaction",
        ] {
            assert!(!scans(Engine::SqlServer, sql), "{sql}");
        }
        assert!(!scans(Engine::MySql, "show tables"));
        assert!(!scans(Engine::MongoDb, "db.a.find()"));
    }
}
