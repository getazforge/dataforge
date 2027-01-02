use async_trait::async_trait;
use df_driver_api::{Column, DriverError, ErrorKind, ExecOutcome, Param, Row, RowSet, RowStream};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Rows, Statement, params_from_iter};
use tokio::sync::oneshot;

use crate::link::{Link, Request, Requests};
use crate::{decode, error};

/// The most rows a stream reads ahead to name the columns that have no declared type.
const NAMING_ROWS: usize = 1_000;

/// Runs one statement with `params` bound to its placeholders, in order.
pub(crate) fn run(
    conn: &Connection,
    sql: &str,
    params: &[Option<Param>],
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    let mut statement = match conn.prepare(sql) {
        Ok(statement) => statement,
        // Nothing but comments or blanks.
        Err(rusqlite::Error::Empty) => return Ok(ExecOutcome::Command { rows_affected: 0 }),
        Err(e) => return Err(error::from_sqlite(e)),
    };
    if statement.column_count() == 0 {
        // SQLite's change count keeps its old value through a statement that changes
        // no row, such as `create table`; the running total tells them apart.
        let before = conn.total_changes();
        let changes = statement
            .execute(params_from_iter(params.iter().map(bound)))
            .map_err(error::from_sqlite)?;
        let rows_affected = if conn.total_changes() == before {
            0
        } else {
            changes as u64
        };
        return Ok(ExecOutcome::Command { rows_affected });
    }
    read_rows(&mut statement, params, max_rows).map(ExecOutcome::Rows)
}

/// `param` as SQLite stores it: text stays text and bytes are a blob.
fn bound(param: &Option<Param>) -> ValueRef<'_> {
    match param {
        None => ValueRef::Null,
        Some(Param::Text(text)) => ValueRef::Text(text.as_bytes()),
        Some(Param::Bytes(bytes)) => ValueRef::Blob(bytes),
    }
}

fn read_rows(
    statement: &mut Statement<'_>,
    params: &[Option<Param>],
    max_rows: usize,
) -> Result<RowSet, DriverError> {
    let mut result = RowSet {
        columns: columns(statement),
        ..RowSet::default()
    };
    // A write with `returning` is stepped to its end, so that a failure to commit is
    // reported; a query stops as soon as it is known to have more rows.
    let readonly = statement.readonly();
    let width = result.columns.len();
    let mut rows = statement
        .query(params_from_iter(params.iter().map(bound)))
        .map_err(error::from_sqlite)?;
    while let Some(row) = rows.next().map_err(error::from_sqlite)? {
        if result.rows.len() < max_rows {
            decode::name_untyped(row, &mut result.columns);
            result.rows.push(decode::text_row(row, width)?);
        } else {
            result.has_more = true;
            if readonly {
                break;
            }
        }
    }
    Ok(result)
}

/// Rows of a running statement. The statement stays on the connection's thread, which
/// steps it as batches are asked for, until the stream is dropped.
pub(crate) struct SqliteRowStream<'a> {
    link: &'a Link,
    columns: Vec<Column>,
}

/// Starts `sql`, which must return rows, without reading any of them yet.
pub(crate) async fn scan(link: &Link, sql: String) -> Result<SqliteRowStream<'_>, DriverError> {
    let (tx, reply) = oneshot::channel();
    link.send(Request::Run(Box::new(move |conn, inbox| {
        stream(conn, &sql, tx, inbox);
    })))?;
    // Built before waiting: dropped on any way out, it releases the thread.
    let mut rows = SqliteRowStream {
        link,
        columns: Vec::new(),
    };
    rows.columns = link.answer(reply).await?;
    Ok(rows)
}

/// The connection thread's side of a stream.
fn stream(
    conn: &Connection,
    sql: &str,
    started: oneshot::Sender<Result<Vec<Column>, DriverError>>,
    inbox: &mut Requests,
) {
    // A send that fails means the caller stopped waiting: there is nobody to tell.
    let mut statement = match conn.prepare(sql) {
        Ok(statement) if statement.column_count() > 0 => statement,
        Ok(_) | Err(rusqlite::Error::Empty) => {
            let _ = started.send(Err(DriverError::new(
                ErrorKind::Unsupported,
                "the statement does not return rows",
            )));
            return;
        }
        Err(e) => {
            let _ = started.send(Err(error::from_sqlite(e)));
            return;
        }
    };
    let mut columns = columns(&statement);
    let mut rows = match statement.query([]) {
        Ok(rows) => rows,
        Err(e) => {
            let _ = started.send(Err(error::from_sqlite(e)));
            return;
        }
    };
    // Stepping a finished statement again would restart it.
    let mut finished = false;
    // The columns are sent before any batch is asked for, so those without a declared
    // type are named from rows read now and held for the first batch.
    let mut held = Ok(Vec::new());
    while let Ok(ahead) = &mut held
        && !finished
        && ahead.len() < NAMING_ROWS
        && columns.iter().any(|column| column.type_name.is_empty())
    {
        match read_batch(&mut rows, &mut columns, 1, &mut finished) {
            Ok(row) => ahead.extend(row),
            // The first batch reports it.
            Err(e) => {
                held = Err(e);
                finished = true;
            }
        }
    }
    if started.send(Ok(columns.clone())).is_err() {
        return;
    }
    while let Some(Request::Batch(max, reply)) = inbox.blocking_recv() {
        let batch = std::mem::replace(&mut held, Ok(Vec::new())).and_then(|mut batch| {
            let later = batch.split_off(max.min(batch.len()));
            let more = read_batch(&mut rows, &mut columns, max - batch.len(), &mut finished)?;
            batch.extend(more);
            held = Ok(later);
            Ok(batch)
        });
        let _ = reply.send(batch);
    }
}

fn read_batch(
    rows: &mut Rows<'_>,
    columns: &mut [Column],
    max: usize,
    finished: &mut bool,
) -> Result<Vec<Row>, DriverError> {
    let mut batch = Vec::with_capacity(max.min(4096));
    while batch.len() < max && !*finished {
        match rows.next().map_err(error::from_sqlite)? {
            Some(row) => {
                decode::name_untyped(row, columns);
                batch.push(decode::text_row(row, columns.len())?);
            }
            None => *finished = true,
        }
    }
    Ok(batch)
}

#[async_trait]
impl RowStream for SqliteRowStream<'_> {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    async fn next_batch(&mut self, max: usize) -> Result<Vec<Row>, DriverError> {
        let (tx, reply) = oneshot::channel();
        self.link.send(Request::Batch(max, tx))?;
        self.link.answer(reply).await
    }
}

impl Drop for SqliteRowStream<'_> {
    fn drop(&mut self) {
        // Fails when the thread is already gone.
        let _ = self.link.send(Request::EndScan);
    }
}

/// The declared type is only a hint: each value has its own. Expressions have none, and
/// are named by [`decode::name_untyped`] as rows are read.
fn columns(statement: &Statement<'_>) -> Vec<Column> {
    statement
        .columns()
        .map(|c| Column {
            name: c.name().to_owned(),
            type_name: c.decl_type().unwrap_or_default().to_owned(),
        })
        .collect()
}
