//! `grid_aggregate`: select the first cells of a column and read their count and sum.

use std::time::Instant;

use anyhow::anyhow;
use df_core::grid::aggregate;

use super::{
    Check, DEFAULT_PAGE_SIZE, OpError, OpOutcome, OpResult, Params, open_grid, open_session,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

/// The selection size of the latency limit.
const TIMED_CELLS: usize = 100_000;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "order_by", "column", "first_rows"])?;
    let column = params.str("column")?;
    let first_rows = usize::try_from(params.u64("first_rows")?)?;
    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        params.str("table")?,
        first_rows.max(DEFAULT_PAGE_SIZE),
    )
    .await?;
    grid.apply("", params.str("order_by")?).await?;
    grid.take_sent();

    let window = grid.window();
    let index = window
        .columns
        .iter()
        .position(|c| c.name == column)
        .ok_or_else(|| OpError::Failed(anyhow!("no column `{column}`")))?;
    let selection = window
        .rows
        .get(..first_rows)
        .ok_or_else(|| OpError::Failed(anyhow!("only {} rows are loaded", window.rows.len())))?;
    let cells = || selection.iter().map(|row| row[index].as_deref());
    let summary = aggregate(cells()).to_string();

    // The same cells repeated up to the selection size of the latency limit.
    let started = Instant::now();
    std::hint::black_box(aggregate(cells().cycle().take(TIMED_CELLS)));
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;

    let sent = grid.take_sent();
    let report = report_checks(case, |line| {
        line.starts_with("count = ").then(|| {
            Check::new(
                summary == line && sent.is_empty(),
                format!("app reports: {summary}; statements sent: {sent:?}"),
            )
        })
    });
    Ok(OpOutcome {
        sent,
        report,
        measured: [("update_ms_max_for_100k_cells".to_owned(), elapsed)].into(),
        ..OpOutcome::default()
    })
}
