//! `compare_structure`: compare two schemas and, when the case says so, apply the
//! migration script through its confirmation.

use anyhow::anyhow;
use df_core::{ConfirmAnswer, TxMode, TxState};
use df_driver_api::Engine;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["origin", "target", "apply"])?;
    let (origin, target) = (params.str("origin")?, params.str("target")?);
    let mut session = open_session(env, None).await?;
    // The session was just opened: nothing is open on it.
    let comparison = df_core::compare_schemas(
        Engine::Postgres,
        session.as_mut(),
        TxState::Idle,
        origin,
        target,
    )
    .await?;
    let read = session.take_sent();
    if !params.bool("apply", false)? {
        return Ok(OpOutcome {
            sent: comparison.statements(false),
            ..OpOutcome::default()
        });
    }

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let confirmation = || {
        comparison
            .confirmation(false)
            .ok_or_else(|| OpError::Failed(anyhow!("there is nothing to apply")))
    };
    // First the user looks at the script and cancels.
    let shown = confirmation()?;
    let script = shown.script().to_owned();
    let cancelled = shown.answer(ConfirmAnswer::Cancel, &mut tab).await;
    let sent_on_cancel = tab.take_sent();
    let run = confirmation()?.answer(ConfirmAnswer::Run, &mut tab).await;
    let sent_on_confirm = tab.take_sent();

    // Comparing only reads, and the tab gets the script only once it is confirmed.
    let only_read = read.iter().all(|sql| {
        ["select", "with", "begin read only", "set local", "rollback"]
            .iter()
            .any(|start| sql.trim_start().starts_with(start))
    });
    let statements: Vec<String> = df_sql::split(&script)
        .iter()
        .map(|s| s.text.to_owned())
        .collect();
    let applied: Vec<&String> = sent_on_confirm
        .iter()
        .filter(|sql| !["begin", "commit"].contains(&sql.as_str()))
        .collect();
    let report = report_checks(case, |line| {
        (line == "applying the script asks for confirmation (DataGrip does not)").then(|| {
            Check::new(
                only_read
                    && cancelled.is_none()
                    && sent_on_cancel.is_empty()
                    && applied.iter().copied().eq(&statements),
                format!(
                    "read: {read:?}; sent on Cancel: {sent_on_cancel:?}; on confirm: {sent_on_confirm:?}"
                ),
            )
        })
    });
    Ok(OpOutcome {
        error: run.as_ref().and_then(first_error),
        sent: [read, sent_on_cancel, sent_on_confirm].concat(),
        report,
        ..OpOutcome::default()
    })
}
