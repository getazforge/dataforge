use std::pin::pin;

use df_driver_api::{Column, DriverError, ExecOutcome, RowSet};
use futures_util::TryStreamExt;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Row, Statement};

use crate::{decode, error};

/// Runs one statement. Rows are pulled from the socket one by one: reading stops after
/// `max_rows` (plus one to learn whether more exist), so memory stays bounded however
/// large the result. Dropping the stream makes `tokio-postgres` discard the rest.
pub(crate) async fn run(
    client: &Client,
    sql: &str,
    max_rows: usize,
) -> Result<ExecOutcome, DriverError> {
    let statement = client.prepare(sql).await.map_err(error::from_pg)?;
    if statement.columns().is_empty() {
        let rows_affected = client
            .execute(&statement, &[])
            .await
            .map_err(error::from_pg)?;
        return Ok(ExecOutcome::Command { rows_affected });
    }
    let rows = read_rows(client, &statement, max_rows).await?;
    Ok(ExecOutcome::Rows(rows))
}

async fn read_rows(
    client: &Client,
    statement: &Statement,
    max_rows: usize,
) -> Result<RowSet, DriverError> {
    let no_params: [&(dyn ToSql + Sync); 0] = [];
    let mut stream = pin!(
        client
            .query_raw(statement, no_params)
            .await
            .map_err(error::from_pg)?
    );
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
