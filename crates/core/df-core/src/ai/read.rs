//! Running one read: on a session and in a transaction that the server itself keeps
//! from writing, never committed, and stopped on the server when it takes too long.

use std::collections::VecDeque;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    Canceller, Closer, Column, DriverError, Engine, ExecOutcome, Row, RowSet, RowStream, Session,
};
use df_sql::Dialect;
use df_sql::explain::{ExplainOptions, explain};
use serde::Serialize;

use super::cursor::{Cursor, UNUSED};
use super::limits::{ANSWER_BYTES, CELL_BYTES, cut, fits, fitting};
use super::{AiError, Assistant, guard, showplan};

const DEFAULT_ROWS: usize = 100;
const MAX_ROWS: usize = 1000;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a cancel and the statement it stops have to finish.
const CANCEL_GRACE: Duration = Duration::from_secs(5);
const TOO_LARGE: &str = "one row is too large for an answer; select fewer columns";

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
    /// What [`Assistant::next_page`] takes to go on after these rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReadColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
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
        let saved = self.shared(name)?;
        let engine = saved.profile.config.engine;
        // Refused before anything is connected or sent.
        let sql = guard::statement(engine, sql)?;
        let max = max_rows.unwrap_or(DEFAULT_ROWS).clamp(1, MAX_ROWS);
        let mut session = self.open(&saved).await?;
        let bounds = Bounds::of(session.as_ref(), limit(timeout));
        if !can_scan(engine, sql) {
            let rows = bounds.run(first_rows(session.as_mut(), engine, sql, max));
            return Ok(answer(rows.await?, CELL_BYTES));
        }
        let sql = sql.to_owned();
        let read = Read { engine, sql, max };
        self.page_of(Cursor::start(name, session, bounds, read, UNUSED))
            .await
    }

    /// The server's estimated plan of `sql`, which is not run.
    pub async fn explain(
        &self,
        name: &str,
        sql: &str,
        timeout: Option<Duration>,
    ) -> Result<ReadAnswer, AiError> {
        let saved = self.shared(name)?;
        let engine = saved.profile.config.engine;
        let sql = guard::statement(engine, sql)?;
        let mut session = self.open(&saved).await?;
        let bounds = Bounds::of(session.as_ref(), limit(timeout));
        let rows = bounds.run(plan(session.as_mut(), engine, sql)).await?;
        // A plan can be one long value.
        Ok(answer(rows, ANSWER_BYTES))
    }
}

fn limit(timeout: Option<Duration>) -> Duration {
    timeout.unwrap_or(DEFAULT_TIMEOUT).min(MAX_TIMEOUT)
}

/// Whether `sql` says that it returns rows before it runs, as a scan needs. MySQL's
/// `show` and `describe` do not always.
fn can_scan(engine: Engine, sql: &str) -> bool {
    let starts = |word: &str| {
        sql.get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    !(engine.speaks_mysql() && (starts("show") || starts("desc")))
}

/// How long a call's work on its session may take, and the handles to stop it, taken
/// before the work borrows the session.
#[derive(Debug)]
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

    /// [`Self::run`] on a session that stays open.
    pub(super) async fn in_time<T>(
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

/// What makes the server keep the statements that follow from writing, or at least what
/// they write.
fn read_only_transaction(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => &["begin read only"],
        // The session's mode decides what a quote and a backslash mean, and the guard
        // reads them as the default does. The server hangs up on a client that leaves
        // rows unread for `net_write_timeout`, so it is longer than a cursor waits.
        Engine::MySql | Engine::MariaDb => &[
            "set session sql_mode = '', net_write_timeout = 600",
            "start transaction read only",
        ],
        // No read-only mode: nothing is committed, and see `check_on_server`.
        Engine::SqlServer => &["begin transaction"],
        // The file is opened read-only.
        _ => &[],
    }
}

/// Begins what keeps the statements that follow from writing; it ends with the session.
pub(crate) async fn start_reading(
    session: &mut dyn Session,
    engine: Engine,
) -> Result<(), DriverError> {
    for statement in read_only_transaction(engine) {
        session.execute(statement, 1).await?;
    }
    Ok(())
}

/// Where there is no read-only mode, the server's plan has to show a single select.
pub(crate) async fn check_on_server(
    session: &mut dyn Session,
    engine: Engine,
    sql: &str,
) -> Result<(), AiError> {
    if engine == Engine::SqlServer {
        showplan::of_one_select(session, sql).await?;
    }
    Ok(())
}

/// One statement that reads, and how many of its rows make a page.
#[derive(Debug)]
pub(super) struct Read {
    pub engine: Engine,
    pub sql: String,
    pub max: usize,
}

impl Read {
    /// Starts the statement. Its transaction ends with the session.
    pub(super) async fn start<'a>(
        &self,
        session: &'a mut dyn Session,
    ) -> Result<Rows<'a>, AiError> {
        start_reading(session, self.engine).await?;
        check_on_server(session, self.engine, &self.sql).await?;
        Ok(Rows {
            stream: session.scan(&self.sql).await?,
            held: VecDeque::new(),
        })
    }
}

/// The rows of a running statement, read no further than the page asked for.
pub(super) struct Rows<'a> {
    stream: Box<dyn RowStream + 'a>,
    /// Read and not given yet, each with how many of its values were cut.
    held: VecDeque<(Row, usize)>,
}

impl Rows<'_> {
    /// The next rows, at most `max` of them and no more than an answer holds.
    pub(super) async fn page(&mut self, max: usize) -> Result<ReadAnswer, AiError> {
        // One more than asked for tells whether there are more.
        while self.held.len() <= max {
            let batch = self.stream.next_batch(max + 1 - self.held.len()).await?;
            if batch.is_empty() {
                break;
            }
            self.held.extend(batch.into_iter().map(|mut row| {
                let cuts = cut_row(&mut row, CELL_BYTES);
                (row, cuts)
            }));
        }
        let mut used = 0;
        let (columns, columns_cut) = fitting(read_columns(self.stream.columns()), &mut used);
        let (mut rows, mut cut_values) = (Vec::new(), 0);
        while rows.len() < max
            && let Some((row, cuts)) = self.held.pop_front_if(|(row, _)| fits(row, &mut used))
        {
            rows.push(row);
            cut_values += cuts;
        }
        let more_rows = !self.held.is_empty();
        if columns_cut || rows.is_empty() && more_rows {
            return Err(AiError::Refused(TOO_LARGE));
        }
        Ok(ReadAnswer {
            columns,
            rows,
            more_rows,
            cut_values,
            cursor: None,
        })
    }
}

async fn plan(session: &mut dyn Session, engine: Engine, sql: &str) -> Result<RowSet, AiError> {
    if engine == Engine::SqlServer {
        return showplan::of_one_select(session, sql).await;
    }
    first_rows(session, engine, &explaining(engine, sql)?, MAX_ROWS).await
}

/// The first `max` rows of `sql`, with no way to the ones after them.
async fn first_rows(
    session: &mut dyn Session,
    engine: Engine,
    sql: &str,
    max: usize,
) -> Result<RowSet, AiError> {
    start_reading(session, engine).await?;
    match session.execute(sql, max).await? {
        ExecOutcome::Rows(rows) => Ok(rows),
        ExecOutcome::Command { .. } => Ok(RowSet::default()),
    }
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

fn read_columns(columns: &[Column]) -> Vec<ReadColumn> {
    let named = |column: &Column| ReadColumn {
        name: column.name.clone(),
        type_name: column.type_name.clone(),
    };
    columns.iter().map(named).collect()
}

/// Cuts each value to `max` bytes and says how many were longer.
fn cut_row(row: &mut Row, max: usize) -> usize {
    row.iter_mut()
        .flatten()
        .map(|value| usize::from(cut(value, max)))
        .sum()
}

/// `read` cut to what one answer holds.
fn answer(mut read: RowSet, cell_bytes: usize) -> ReadAnswer {
    let mut used = 0;
    let (columns, columns_cut) = fitting(read_columns(&read.columns), &mut used);
    let cuts = read.rows.iter_mut().map(|row| cut_row(row, cell_bytes));
    let cut_values = cuts.sum();
    let (rows, rows_cut) = fitting(read.rows, &mut used);
    ReadAnswer {
        columns,
        rows,
        more_rows: read.has_more || rows_cut || columns_cut,
        cut_values,
        cursor: None,
    }
}
