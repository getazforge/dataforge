//! `grid_filter_sort`: type a WHERE and ORDER BY in a table tab and apply them.

use super::{
    Check, DEFAULT_PAGE_SIZE, OpOutcome, OpResult, Params, open_grid, open_session, report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "where", "order_by"])?;
    let filter = params.opt_str("where")?.unwrap_or_default();
    let order = params.opt_str("order_by")?.unwrap_or_default();
    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        params.str("table")?,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    let before = grid.window().clone();

    let applied = grid.apply(filter, order).await;
    let window = grid.window().clone();
    let clauses_kept = grid.filter() == filter && grid.order() == order;

    let outcome = OpOutcome {
        sent: grid.take_sent(),
        error: applied.err().map(|e| e.to_string()),
        ..OpOutcome::default()
    };
    let report = report_checks(case, |line| {
        if let Some(rest) = line.strip_prefix("first row shown is ") {
            // "<column> <value> with <column> <value>"
            let (first, second) = rest.split_once(" with ")?;
            let pairs = [first.split_once(' ')?, second.split_once(' ')?];
            let row = window.rows.first();
            let shown = |column: &str| {
                let index = window.columns.iter().position(|c| c.name == column)?;
                row.and_then(|r| r[index].clone())
            };
            let ok = pairs
                .iter()
                .all(|(column, value)| shown(column).as_deref() == Some(*value));
            return Some(Check::new(ok, format!("first row: {row:?}")));
        }
        match line {
            "the generated clauses stay visible and editable in the tab" => Some(Check::new(
                clauses_kept,
                format!(
                    "tab shows where `{}` order by `{}`",
                    grid.filter(),
                    grid.order()
                ),
            )),
            "the grid keeps the rows it had; the filter field stays editable" => Some(Check::new(
                window == before && grid.filter() == filter,
                format!(
                    "rows kept: {}; filter field: `{}`",
                    window == before,
                    grid.filter()
                ),
            )),
            _ => None,
        }
    });
    Ok(OpOutcome { report, ..outcome })
}
