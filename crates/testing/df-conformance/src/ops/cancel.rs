//! `cancel`: run a statement, press Stop after a delay, then run another statement in
//! the same tab.

use std::time::{Duration, Instant};

use df_core::TxMode;
use df_driver_api::{ExecOutcome, RowSet};

use super::{Check, OpOutcome, OpResult, Params, first_error, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "cancel_after_ms", "then"])?;
    let statement = params.str("statement")?;
    let delay = Duration::from_millis(params.u64("cancel_after_ms")?);
    let mut tab = open_query_tab(env, TxMode::Auto).await?;

    let canceller = tab.canceller();
    let stop = tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        canceller.cancel().await
    });
    let started = Instant::now();
    let cancelled = tab.run_script(statement).await;
    let cancel_ms = started.elapsed().saturating_sub(delay).as_secs_f64() * 1000.0;
    stop.await??;

    let next = tab.run_script(params.str("then")?).await;
    let next_value = next.first().and_then(|r| match &r.outcome {
        Ok(ExecOutcome::Rows(RowSet { rows, .. })) => {
            rows.first().and_then(|row| row.first().cloned().flatten())
        }
        _ => None,
    });

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: first_error(&cancelled),
        ..OpOutcome::default()
    };
    outcome.measured.insert("cancel_ms_max".into(), cancel_ms);
    outcome.report = report_checks(case, |line| match line {
        "the statement ends within 1 s of pressing Stop" => Some(Check::new(
            cancel_ms <= 1000.0,
            format!("ended {cancel_ms:.0} ms after Stop"),
        )),
        "the next statement in the same tab returns 1 without reconnecting" => Some(Check::new(
            next_value.as_deref() == Some("1"),
            format!(
                "same tab returned {next_value:?}; error: {:?}",
                first_error(&next)
            ),
        )),
        _ => None,
    });
    Ok(outcome)
}
