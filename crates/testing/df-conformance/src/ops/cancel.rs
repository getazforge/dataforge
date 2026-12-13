//! `cancel`: run a statement, press Stop after a delay, then run another statement in
//! the same tab (`then`, `select 1` when the case names none).

use std::time::{Duration, Instant};

use df_core::{OnError, ScriptMode, TxMode};
use df_driver_api::{ExecOutcome, RowSet};

use super::{Check, OpOutcome, OpResult, Params, first_error, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "cancel_after_ms", "after_ms", "then"])?;
    let statement = params.str("statement")?;
    // Cases name the delay either way.
    let delay_key = if params.is_unset("after_ms") {
        "cancel_after_ms"
    } else {
        "after_ms"
    };
    let delay = Duration::from_millis(params.u64(delay_key)?);
    let then = params.opt_str("then")?.unwrap_or("select 1");
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let mode = ScriptMode::PerStatement(OnError::Stop);

    let canceller = tab.canceller();
    let stop = tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        canceller.cancel().await
    });
    let started = Instant::now();
    let cancelled = tab.run_script(statement, mode).await;
    let cancel_ms = started.elapsed().saturating_sub(delay).as_secs_f64() * 1000.0;
    stop.await??;

    let next = tab.run_script(then, mode).await;
    let next_value = next.statements.first().and_then(|r| match &r.outcome {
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
        "the statement ends within 1 s of pressing Stop"
        | "the statement ends within 1 s of the cancel request" => Some(Check::new(
            cancel_ms <= 1000.0,
            format!("ended {cancel_ms:.0} ms after Stop"),
        )),
        "the next statement in the same tab returns 1 without reconnecting"
        | "the same session runs `select 1` afterwards" => Some(Check::new(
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
