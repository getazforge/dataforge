//! `grid_find`: find a text among the loaded cells of a table grid.

use std::time::Instant;

use df_core::grid::Window;
use df_core::grid::find::find;

use super::{
    Check, DEFAULT_PAGE_SIZE, OpOutcome, OpResult, Params, count_of, open_grid, open_session,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

/// The window of the latency limit: 1,000,000 cells.
const TIMED_ROWS: usize = 100_000;
const TIMED_COLUMNS: usize = 10;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "text"])?;
    let text = params.str("text")?;
    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        params.str("table")?,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    grid.take_sent();

    let found = find(grid.window(), text).cells().len();
    let sent = grid.take_sent();

    let window = timed_window();
    let started = Instant::now();
    std::hint::black_box(find(&window, text));
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;

    let summary = format!("{} are highlighted", count_of(found, "cell"));
    let report = report_checks(case, |line| {
        line.ends_with(" highlighted").then(|| {
            Check::new(
                summary == line && sent.is_empty(),
                format!("app reports: {summary}; statements sent: {sent:?}"),
            )
        })
    });
    Ok(OpOutcome {
        sent,
        report,
        measured: [("find_ms_max_for_1m_cells".to_owned(), elapsed)].into(),
        ..OpOutcome::default()
    })
}

/// A synthetic window where every cell holds text, so that each one is searched.
fn timed_window() -> Window {
    let row = |row| {
        (0..TIMED_COLUMNS)
            .map(|column| Some(format!("Value {row} of column {column}")))
            .collect()
    };
    Window {
        rows: (0..TIMED_ROWS).map(row).collect(),
        ..Window::default()
    }
}
