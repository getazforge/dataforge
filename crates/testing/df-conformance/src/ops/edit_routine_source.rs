//! `edit_routine_source`: read a function's source, edit it and apply it, previewed.

use anyhow::anyhow;
use df_core::{ConfirmAnswer, Explorer, ScriptConfirmation, TxMode};
use df_driver_api::Engine;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session,
    probe_state, report_checks, script_of,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["routine", "replace"])?;
    let mut explorer = Explorer::new(open_session(env, None).await?);
    let mut source = explorer.routine_source(params.str("routine")?).await?;
    for (from, to) in params.values("replace")? {
        if !source.contains(&from) {
            return Err(OpError::Failed(anyhow!("`{from}` is not in: {source}")));
        }
        source = source.replace(&from, to.as_deref().unwrap_or_default());
    }

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let confirmation = ScriptConfirmation::edit_routine(Engine::Postgres, &source)?;
    let shown = confirmation.script().to_owned();
    let sent_before = tab.take_sent();
    let before = probe_state(env, case).await?;
    let run = confirmation.answer(ConfirmAnswer::Run, &mut tab).await;
    let sent = tab.take_sent();
    let applied = script_of(&sent);

    let report = report_checks(case, |line| match line {
        "a preview of the statement is shown before it is applied" => {
            let untouched = before
                .as_ref()
                .is_some_and(|probe| Some(&probe.seen) != probe.expected.as_ref());
            Some(Check::new(
                sent_before.is_empty() && untouched && applied == shown,
                format!(
                    "shown: {shown:?}; sent before the answer: {sent_before:?}; state then: \
                     {before:?}; applied: {applied:?}"
                ),
            ))
        }
        _ => None,
    });

    Ok(OpOutcome {
        error: run.as_ref().and_then(first_error),
        sent,
        report,
        ..OpOutcome::default()
    })
}
