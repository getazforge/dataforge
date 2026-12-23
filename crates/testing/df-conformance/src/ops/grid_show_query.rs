//! `grid_show_query`: show the statement behind a filtered and sorted table tab.

use df_driver_api::ExecOutcome;

use super::{
    Check, DEFAULT_PAGE_SIZE, OpOutcome, OpResult, Params, open_grid, open_session, report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "where", "order_by"])?;
    let filter = params.str("where")?;
    let order = params.str("order_by")?;
    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        params.str("table")?,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    grid.apply(filter, order).await?;
    let shown = grid.shown_query().to_owned();
    let sent = grid.take_sent();
    let ran = sent.last() == Some(&shown);

    // Run the text as is, away from the tab's session.
    let mut other = open_session(env, None).await?;
    let rerun = match other.execute(&shown, DEFAULT_PAGE_SIZE + 1).await? {
        ExecOutcome::Rows(rows) => rows.rows.into_iter().next(),
        ExecOutcome::Command { .. } => None,
    };
    let window = grid.window();
    let id = window.columns.iter().position(|c| c.name == "id");

    let report = report_checks(case, |line| {
        if let Some(expected) = line
            .strip_prefix("the text shown, run as is, returns the same first row (id ")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            let same = rerun.as_ref() == window.rows.first();
            let found = rerun
                .as_ref()
                .zip(id)
                .and_then(|(row, i)| row[i].as_deref());
            return Some(Check::new(
                ran && same && found == Some(expected),
                format!("statement sent: {ran}; same first row: {same}; id {found:?}: `{shown}`"),
            ));
        }
        match line {
            "it contains the WHERE and ORDER BY that the tab generated" => Some(Check::new(
                shown.contains(&format!(" where {}", grid.filter()))
                    && shown.contains(&format!(" order by {}", grid.order())),
                format!("shown: `{shown}`"),
            )),
            _ => None,
        }
    });
    Ok(OpOutcome {
        sent,
        report,
        ..OpOutcome::default()
    })
}
