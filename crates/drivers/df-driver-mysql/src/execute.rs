use async_trait::async_trait;
use df_driver_api::{Column, DriverError, ErrorKind, ExecOutcome, Param, Row, RowSet, RowStream};
use futures_util::StreamExt;
use mysql_async::prelude::{Protocol, Queryable};
use mysql_async::{
    BinaryProtocol, Conn, DriverError as ClientError, Params, QueryResult, ResultSetStream,
    Statement, Value,
};

use crate::link::Link;
use crate::{decode, diagnostics, error};

/// The server cannot prepare this statement (`begin`, `use`, ...).
const NOT_PREPARABLE: u16 = 1295;

/// Runs one statement with `params` bound to its `?` placeholders.
///
/// Statements are prepared, so that the server refuses a second statement in the same
/// text; only one it cannot prepare is sent as plain text, and never with parameters. One
/// that reads the diagnostics is not even tried, as the refusal would replace them.
pub(crate) async fn run(
    conn: &mut Conn,
    link: &Link,
    sql: &str,
    params: &[Option<Param>],
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    if params.is_empty() && diagnostics::is_read(sql) {
        return run_plain(conn, sql, max_rows).await;
    }
    match conn.prep(sql).await {
        Ok(statement) => {
            check_params(&statement, params.len())?;
            link.check_not_cancelled().await?;
            let result = conn
                .exec_iter(statement, bound(params))
                .await
                .map_err(error::from_mysql)?;
            read(result, max_rows).await
        }
        Err(mysql_async::Error::Server(e)) if e.code == NOT_PREPARABLE && params.is_empty() => {
            link.check_not_cancelled().await?;
            run_plain(conn, sql, max_rows).await
        }
        Err(e) => Err(error::from_statement(e, sql)),
    }
}

async fn run_plain(
    conn: &mut Conn,
    sql: &str,
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    let result = conn
        .query_iter(sql)
        .await
        .map_err(|e| error::from_statement(e, sql))?;
    read(result, max_rows).await
}

/// Refuses a statement that does not take `supplied` values, which includes one with a
/// `:name` and no value. This has to happen before executing: `mysql_async` makes the same
/// check there, but closes the connection on any error that did not come from the server.
fn check_params(statement: &Statement, supplied: usize) -> Result<(), DriverError> {
    let required = statement.num_params();
    if usize::from(required) == supplied {
        return Ok(());
    }
    let mismatch = ClientError::StmtParamsMismatch { required, supplied };
    Err(error::from_mysql(mismatch.into()))
}

fn bound(params: &[Option<Param>]) -> Params {
    if params.is_empty() {
        return Params::Empty;
    }
    let values = params
        .iter()
        .map(|p| match p {
            None => Value::NULL,
            Some(Param::Text(text)) => Value::from(text.as_str()),
            Some(Param::Bytes(bytes)) => Value::Bytes(bytes.clone()),
        })
        .collect();
    Params::Positional(values)
}

/// Keeps the first `max_rows` rows of the first result and reads the rest away, so that
/// memory stays bounded and a late error is reported by the statement that caused it.
async fn read<P: Protocol>(
    mut result: QueryResult<'_, '_, P>,
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    let columns = columns(result.columns_ref());
    if columns.is_empty() {
        let rows_affected = result.affected_rows();
        result.drop_result().await.map_err(error::from_mysql)?;
        return Ok(ExecOutcome::Command { rows_affected });
    }
    let mut set = RowSet {
        columns,
        ..RowSet::default()
    };
    result
        .for_each(|row| {
            if set.rows.len() < max_rows {
                set.rows.push(decode::text_row(row));
            } else {
                set.has_more = true;
            }
        })
        .await
        .map_err(error::from_mysql)?;
    result.drop_result().await.map_err(error::from_mysql)?;
    Ok(ExecOutcome::Rows(set))
}

/// Rows of a running statement, pulled from the socket as batches are asked for.
pub(crate) struct MySqlRowStream<'a> {
    link: &'a Link,
    columns: Vec<Column>,
    /// `None` once the result has ended.
    rows: Option<ResultSetStream<'a, 'a, 'static, mysql_async::Row, BinaryProtocol>>,
}

/// Starts `sql`, which must return rows, without reading any of them yet.
pub(crate) async fn scan<'a>(
    conn: &'a mut Conn,
    link: &'a Link,
    sql: &str,
) -> Result<MySqlRowStream<'a>, DriverError> {
    // Preparing tells whether there are rows before anything is run.
    let statement = conn.prep(sql).await;
    let statement = statement.map_err(|e| error::from_statement(e, sql))?;
    check_params(&statement, 0)?;
    if statement.columns().is_empty() {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            "the statement does not return rows",
        ));
    }
    link.check_not_cancelled().await?;
    let result = conn
        .exec_iter(statement, Params::Empty)
        .await
        .map_err(error::from_mysql)?;
    let columns = columns(result.columns_ref());
    let rows = result.stream_and_drop().await.map_err(error::from_mysql)?;
    Ok(MySqlRowStream {
        link,
        columns,
        rows,
    })
}

#[async_trait]
impl RowStream for MySqlRowStream<'_> {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    async fn next_batch(&mut self, max: usize) -> Result<Vec<Row>, DriverError> {
        if self.link.is_closed() {
            return Err(error::closed());
        }
        let link = self.link;
        let batch = link.guard(read_batch(&mut self.rows, max)).await?;
        if link.cancel_requested() {
            return Err(error::cancelled());
        }
        Ok(batch)
    }
}

async fn read_batch(
    rows: &mut Option<ResultSetStream<'_, '_, 'static, mysql_async::Row, BinaryProtocol>>,
    max: usize,
) -> Result<Vec<Row>, DriverError> {
    let mut batch = Vec::with_capacity(max.min(4096));
    while batch.len() < max {
        let Some(stream) = rows else { break };
        match stream.next().await {
            Some(row) => batch.push(decode::text_row(row.map_err(error::from_mysql)?)),
            None => *rows = None,
        }
    }
    Ok(batch)
}

fn columns(columns: &[mysql_async::Column]) -> Vec<Column> {
    columns
        .iter()
        .map(|c| Column {
            name: c.name_str().into_owned(),
            type_name: decode::type_name(c),
        })
        .collect()
}
