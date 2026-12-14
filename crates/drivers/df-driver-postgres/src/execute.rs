use std::pin::{Pin, pin};

use async_trait::async_trait;
use df_driver_api::{Column, DriverError, ErrorKind, ExecOutcome, RowSet, RowStream};
use futures_util::TryStreamExt;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Row, Statement};

use crate::params::TextParam;
use crate::{decode, error};

/// Runs one statement with `params` bound to its placeholders. Rows are pulled from the
/// socket one by one: reading stops after `max_rows` (plus one to learn whether more
/// exist), so memory stays bounded however large the result. Dropping the stream makes
/// `tokio-postgres` discard the rest.
pub(crate) async fn run(
    client: &Client,
    sql: &str,
    params: &[Option<String>],
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    let statement = client.prepare(sql).await.map_err(error::from_pg)?;
    let params: Vec<TextParam<'_>> = params.iter().map(|p| TextParam(p.as_deref())).collect();
    if statement.columns().is_empty() {
        let rows_affected = client
            .execute_raw(&statement, bound(&params))
            .await
            .map_err(error::from_pg)?;
        return Ok(ExecOutcome::Command { rows_affected });
    }
    let rows = read_rows(client, &statement, &params, max_rows).await?;
    Ok(ExecOutcome::Rows(rows))
}

fn bound<'a>(params: &'a [TextParam<'_>]) -> impl ExactSizeIterator<Item = &'a (dyn ToSql + Sync)> {
    params.iter().map(|p| p as &(dyn ToSql + Sync))
}

/// Rows of a running statement, pulled from the socket as batches are asked for.
pub(crate) struct PgRowStream {
    columns: Vec<Column>,
    rows: Pin<Box<tokio_postgres::RowStream>>,
    /// The server sent the end of the result; polling again would fail.
    finished: bool,
}

/// Starts `sql`, which must return rows, without reading any of them yet.
pub(crate) async fn scan(client: &Client, sql: &str) -> Result<PgRowStream, DriverError> {
    let statement = client.prepare(sql).await.map_err(error::from_pg)?;
    if statement.columns().is_empty() {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            "the statement does not return rows",
        ));
    }
    Ok(PgRowStream {
        columns: columns(&statement),
        rows: Box::pin(start(client, &statement, &[]).await?),
        finished: false,
    })
}

#[async_trait]
impl RowStream for PgRowStream {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    async fn next_batch(&mut self, max: usize) -> Result<Vec<Vec<Option<String>>>, DriverError> {
        let mut batch = Vec::with_capacity(max.min(4096));
        while batch.len() < max && !self.finished {
            match self.rows.try_next().await.map_err(error::from_pg)? {
                Some(row) => batch.push(text_row(&row)),
                None => self.finished = true,
            }
        }
        Ok(batch)
    }
}

async fn start(
    client: &Client,
    statement: &Statement,
    params: &[TextParam<'_>],
) -> Result<tokio_postgres::RowStream, DriverError> {
    client
        .query_raw(statement, bound(params))
        .await
        .map_err(error::from_pg)
}

async fn read_rows(
    client: &Client,
    statement: &Statement,
    params: &[TextParam<'_>],
    max_rows: usize,
) -> Result<RowSet, DriverError> {
    let mut stream = pin!(start(client, statement, params).await?);
    let mut result = RowSet {
        columns: columns(statement),
        ..RowSet::default()
    };
    while let Some(row) = stream.try_next().await.map_err(error::from_pg)? {
        if result.rows.len() == max_rows {
            result.has_more = true;
            break;
        }
        result.rows.push(text_row(&row));
    }
    Ok(result)
}

fn columns(statement: &Statement) -> Vec<Column> {
    statement
        .columns()
        .iter()
        .map(|c| Column {
            name: c.name().to_owned(),
            type_name: c.type_().name().to_owned(),
        })
        .collect()
}

fn text_row(row: &Row) -> Vec<Option<String>> {
    (0..row.len()).map(|i| decode::cell_text(row, i)).collect()
}
