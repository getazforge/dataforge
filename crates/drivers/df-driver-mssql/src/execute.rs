use df_driver_api::{DriverError, ErrorKind, ExecOutcome, Param, RowSet};
use tiberius::Query;
use tiberius::QueryStream;

use crate::decode::Results;
use crate::error;
use crate::link::{Client, Link};
use crate::placeholders::Statement;

/// A result's row counts are not in what `tiberius` returns for it, so a statement
/// without rows is asked about afterwards. A batch reports its last statement's count.
const ROWS_AFFECTED: &str = "select rowcount_big()";

/// The column of the plan that answers [`ROWS_AFFECTED`] under `set showplan_xml on`,
/// where it is not run either.
const SHOWPLAN_COLUMN: &str = "Microsoft SQL Server 2005 XML Showplan";

/// Starts `statement`. Without values it is a batch of its own, so that temporary tables
/// and `set` options outlive it; with values it runs under `sp_executesql`.
pub(crate) async fn start(
    client: &mut Client,
    statement: Statement,
) -> Result<QueryStream<'_>, DriverError> {
    let stream = if statement.values.is_empty() {
        client.simple_query(statement.sql).await
    } else {
        let mut query = Query::new(statement.sql);
        for value in statement.values {
            match value {
                Param::Text(text) => query.bind(text),
                Param::Bytes(bytes) => query.bind(bytes),
            }
        }
        query.query(client).await
    };
    stream.map_err(error::from_tiberius)
}

/// Keeps the first `max_rows` rows of the first result and reads the rest away, so that
/// memory stays bounded and a late error is reported by the statement that caused it.
pub(crate) async fn run(
    client: &mut Client,
    link: &Link,
    statement: Statement,
    max_rows: usize,
    sent: &mut Vec<String>,
) -> Result<ExecOutcome, DriverError> {
    let mut results = Results::open(start(client, statement).await?, link).await?;
    if results.columns.is_empty() {
        drop(results);
        sent.push(ROWS_AFFECTED.to_owned());
        let rows_affected = rows_affected(client).await?;
        return Ok(ExecOutcome::Command { rows_affected });
    }
    let mut set = RowSet {
        columns: results.columns.clone(),
        ..RowSet::default()
    };
    while let Some(row) = results.next_row().await? {
        if set.rows.len() < max_rows {
            set.rows.push(row);
        } else {
            set.has_more = true;
        }
    }
    Ok(ExecOutcome::Rows(set))
}

async fn rows_affected(client: &mut Client) -> Result<u64, DriverError> {
    let row = client
        .simple_query(ROWS_AFFECTED)
        .await
        .map_err(error::from_tiberius)?
        .into_row()
        .await
        .map_err(error::from_tiberius)?;
    let plan = row.as_ref().and_then(|row| row.columns().first());
    // Then the statement only set something in the session, and affected no row.
    if plan.is_some_and(|column| column.name() == SHOWPLAN_COLUMN) {
        return Ok(0);
    }
    row.and_then(|row| row.try_get::<i64, _>(0).ok().flatten())
        .and_then(|count| u64::try_from(count).ok())
        .ok_or_else(|| DriverError::new(ErrorKind::Server, "the server did not report a row count"))
}
