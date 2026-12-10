//! `run_script`: run statements in one query tab, then commit or roll back.

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, probe_state,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["tx_mode", "statements", "then"])?;
    let mut tab = open_query_tab(env, params.tx_mode()?).await?;
    let script = params.strings("statements")?.join(";\n");
    let results = tab.run_script(&script).await;

    // What another session sees before the transaction ends.
    let before = probe_state(env, case).await?.map(|p| p.seen);
    match params.opt_str("then")? {
        None => {}
        Some("commit") => tab.commit().await?,
        Some("rollback") => tab.rollback().await?,
        Some(other) => {
            return Err(OpError::Pending(format!(
                "`then: {other}` is not implemented yet"
            )));
        }
    }
    let after = probe_state(env, case).await?.map(|p| p.seen);

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: first_error(&results),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| {
        let rest = line.strip_prefix("before Commit a second session counts ")?;
        let (expected_before, expected_after) =
            rest.split_once(" rows; after Commit it counts ")?;
        Some(Check::new(
            before.as_deref() == Some(expected_before) && after.as_deref() == Some(expected_after),
            format!("second session counted {before:?} before Commit and {after:?} after"),
        ))
    });
    Ok(outcome)
}
