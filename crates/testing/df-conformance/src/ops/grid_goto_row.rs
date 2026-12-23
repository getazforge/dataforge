//! `grid_goto_row`: jump to a row of a large table, then count its rows on request.

use std::time::Duration;

use df_core::CoreError;
use df_driver_api::ErrorKind;
use df_sql::quote;

use super::{
    Check, DEFAULT_PAGE_SIZE, OpOutcome, OpResult, Params, open_grid, open_session, report_checks,
    rss_mb, split_table,
};
use crate::case::Case;
use crate::env::Env;

/// Long enough for the count to start on the server, far shorter than the count itself.
const CANCEL_COUNT_AFTER: Duration = Duration::from_millis(50);

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "row"])?;
    let table = params.str("table")?;
    let row = params.u64("row")?;
    let (schema, name) = split_table(table)?;

    let session = open_session(env, None).await?;
    let rss_before = rss_mb();
    let mut grid = open_grid(env, session, table, DEFAULT_PAGE_SIZE).await?;
    grid.goto_row(row).await?;
    let rss_after = rss_mb();
    let window = grid.window().clone();
    let sent_while_moving = grid.take_sent();

    let key = env.native.primary_key(schema, name).await?;
    let [key_column] = key.as_slice() else {
        return Err(
            anyhow::anyhow!("{table} needs a single-column primary key for this check").into(),
        );
    };
    let highest_key = env
        .native
        .value(&format!(
            "select max({}) from {}",
            quote::ident(key_column),
            quote::qualified(schema, name)
        ))
        .await?;
    let key_index = window.columns.iter().position(|c| &c.name == key_column);
    let last_key = key_index.and_then(|i| window.rows.last().and_then(|r| r[i].clone()));

    let cancelled_count = count_cancelled_after(&mut grid, CANCEL_COUNT_AFTER).await;
    let exact = env
        .native
        .value(&format!(
            "select count(*) from {}",
            quote::qualified(schema, name)
        ))
        .await?;
    let counted = grid.count().await?.to_string();
    let counted_on_request = !sent_while_moving.iter().any(|sql| sql.contains("count("));

    let mut outcome = OpOutcome {
        sent: [sent_while_moving, grid.take_sent()].concat(),
        ..OpOutcome::default()
    };
    if let (Some(before), Some(after)) = (rss_before, rss_after) {
        outcome
            .measured
            .insert("rss_growth_mb_max".into(), after - before);
    }
    outcome
        .measured
        .insert("rows_in_memory_max".into(), window.rows.len() as f64);
    outcome.report = report_checks(case, |line| match line {
        "the last row shown has the highest primary key of the table" => Some(Check::new(
            last_key.as_deref() == Some(highest_key.as_str()),
            format!("last row shown has {key_column} {last_key:?}; highest is {highest_key}"),
        )),
        "exact row count is fetched only when asked and can be cancelled" => Some(Check::new(
            counted_on_request && cancelled_count && counted == exact,
            format!(
                "no count while moving: {counted_on_request}; cancel stopped the count: {cancelled_count}; \
                 count on request: {counted} (server: {exact})"
            ),
        )),
        _ => None,
    });
    Ok(outcome)
}

/// Starts a count and cancels it after `delay`; true if it ended as cancelled.
async fn count_cancelled_after(grid: &mut df_core::TableGrid, delay: Duration) -> bool {
    let canceller = grid.canceller();
    let stop = tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        canceller.cancel().await
    });
    let result = grid.count().await;
    let stopped = matches!(stop.await, Ok(Ok(())));
    stopped && matches!(result, Err(CoreError::Driver(ref e)) if e.kind == ErrorKind::Cancelled)
}
