//! Running one read: on a session and in a transaction that the server itself keeps
//! from writing, always rolled back, and stopped on the server when it takes too long.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{Canceller, Closer, DriverError, Engine, ExecOutcome, RowSet, Session};
use df_sql::Dialect;
use df_sql::explain::{ExplainOptions, explain};
use serde::Serialize;

use super::limits::{ANSWER_BYTES, CELL_BYTES, cut, fitting};
use super::{AiError, Assistant, guard, showplan};
use crate::query::transaction::{begin_statement, rollback_statement};

const DEFAULT_ROWS: usize = 100;
const MAX_ROWS: usize = 1000;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a cancel and the statement it stops have to finish.
const CANCEL_GRACE: Duration = Duration::from_secs(5);

/// The rows of a read.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReadAnswer {
    pub columns: Vec<ReadColumn>,
    /// NULL is JSON's `null`; every other value is its text.
    pub rows: Vec<Vec<Option<String>>>,
    /// The result has more rows than these.
    pub more_rows: bool,
    /// Values that are only the start of the server's.
    pub cut_values: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReadColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
}

#[derive(Clone, Copy)]
enum Purpose {
    Rows { max: usize },
    Plan,
}

impl Assistant {
    /// Runs `sql`, one statement that reads, on the data source `name`.
    pub async fn query(
        &self,
        name: &str,
        sql: &str,
        max_rows: Option<usize>,
        timeout: Option<Duration>,
    ) -> Result<ReadAnswer, AiError> {
        let max = max_rows.unwrap_or(DEFAULT_ROWS).clamp(1, MAX_ROWS);
        let rows = self.run(name, sql, Purpose::Rows { max }, timeout).await?;
        Ok(answer(rows, CELL_BYTES))
    }

    /// The server's estimated plan of `sql`, which is not run.
    pub async fn explain(
        &self,
        name: &str,
        sql: &str,
        timeout: Option<Duration>,
    ) -> Result<ReadAnswer, AiError> {
        let rows = self.run(name, sql, Purpose::Plan, timeout).await?;
        // A plan can be one long value.
        Ok(answer(rows, ANSWER_BYTES))
    }

    async fn run(
        &self,
        name: &str,
        sql: &str,
        purpose: Purpose,
        timeout: Option<Duration>,
    ) -> Result<RowSet, AiError> {
        let saved = self.shared(name)?;
        let engine = saved.profile.config.engine;
        // Refused before anything is connected or sent.
        let sql = guard::statement(engine, sql)?;
        let mut session = self.open(&saved).await?;
        let limit = timeout.unwrap_or(DEFAULT_TIMEOUT).min(MAX_TIMEOUT);
        let bounds = Bounds::of(session.as_ref(), limit);
        bounds
            .run(read(session.as_mut(), engine, sql, purpose))
            .await
    }
}

/// How long a call's work on its session may take, and the handles to stop it, taken
/// before the work borrows the session.
pub(super) struct Bounds {
    limit: Duration,
    canceller: Arc<dyn Canceller>,
    closer: Arc<dyn Closer>,
}

impl Bounds {
    pub(super) fn of(session: &dyn Session, limit: Duration) -> Self {
        Self {
            limit,
            canceller: session.canceller(),
            closer: session.closer(),
        }
    }

    /// `work`, or else a cancel sent to the server and [`AiError::TimedOut`]. Either
    /// way the session is closed, which rolls back whatever a failure or a cut result
    /// left open.
    pub(super) async fn run<T>(
        self,
        work: impl Future<Output = Result<T, AiError>>,
    ) -> Result<T, AiError> {
        let done = self.in_time(work).await;
        self.closer.close().await;
        done
    }

    async fn in_time<T>(
        &self,
        work: impl Future<Output = Result<T, AiError>>,
    ) -> Result<T, AiError> {
        let mut work = pin!(work);
        tokio::select! {
            done = &mut work => return done,
            () = tokio::time::sleep(self.limit) => {}
        }
        let stop = async {
            // A cancel that fails leaves the closing of the session to stop the statement.
            let _: Result<(), DriverError> = self.canceller.cancel().await;
            let _ = work.await;
        };
        let _ = tokio::time::timeout(CANCEL_GRACE, stop).await;
        Err(AiError::TimedOut(self.limit))
    }
}

/// What makes the server keep the statements that follow from writing.
fn read_only_transaction(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => &["begin read only"],
        // The session's mode decides what a quote and a backslash mean, and the guard
        // reads them as the default does.
        Engine::MySql | Engine::MariaDb => {
            &["set session sql_mode = ''", "start transaction read only"]
        }
        // The file is opened read-only.
        _ => &[],
    }
}

async fn read(
    session: &mut dyn Session,
    engine: Engine,
    sql: &str,
    purpose: Purpose,
) -> Result<RowSet, AiError> {
    for statement in read_only_transaction(engine) {
        session.execute(statement, 1).await?;
    }
    if engine == Engine::SqlServer {
        // No read-only mode: the server's plan has to show a single select first.
        let plan = showplan::of_one_select(session, sql).await?;
        if matches!(purpose, Purpose::Plan) {
            return Ok(plan);
        }
        session.execute(begin_statement(engine), 1).await?;
    }
    let (statement, max) = match purpose {
        Purpose::Rows { max } => (sql.to_owned(), max),
        Purpose::Plan => (explaining(engine, sql)?, MAX_ROWS),
    };
    let outcome = session.execute(&statement, max).await?;
    let ExecOutcome::Rows(rows) = outcome else {
        return Ok(RowSet::default());
    };
    // With rows still coming, a rollback would first have to read them all.
    if engine != Engine::Sqlite && !rows.has_more {
        session.execute(rollback_statement(engine), 1).await?;
    }
    Ok(rows)
}

fn explaining(engine: Engine, sql: &str) -> Result<String, AiError> {
    let dialect = match engine {
        Engine::Postgres => Dialect::Postgres,
        Engine::MySql => Dialect::MySql,
        // Neither takes MySQL's format names.
        Engine::MariaDb => return Ok(format!("explain {sql}")),
        Engine::Sqlite => return Ok(format!("explain query plan {sql}")),
        _ => return Err(AiError::Unsupported(engine)),
    };
    explain(dialect, sql, ExplainOptions::default()).ok_or(AiError::Unsupported(engine))
}

/// `rows` cut to what one answer holds.
fn answer(rows: RowSet, cell_bytes: usize) -> ReadAnswer {
    let mut used = 0;
    let columns = rows.columns.into_iter().map(|column| ReadColumn {
        name: column.name,
        type_name: column.type_name,
    });
    let (columns, columns_cut) = fitting(columns.collect(), &mut used);
    let mut cut_values = 0;
    let cells = rows.rows.into_iter().map(|mut row| {
        row.truncate(columns.len());
        for value in row.iter_mut().flatten() {
            cut_values += usize::from(cut(value, cell_bytes));
        }
        row
    });
    let cells: Vec<_> = cells.collect();
    let (kept, rows_cut) = fitting(cells, &mut used);
    ReadAnswer {
        columns,
        rows: kept,
        more_rows: rows.has_more || rows_cut || columns_cut,
        cut_values,
    }
}
