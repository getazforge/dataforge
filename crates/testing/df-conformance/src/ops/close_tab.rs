//! `close_tab`: close a query tab that may hold an open transaction, answering the
//! prompt with `answer`.

use anyhow::anyhow;
use df_core::{CloseAnswer, CloseOutcome, OnError, ScriptMode};

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, probe_state,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["tx_mode", "statements", "answer"])?;
    let answer = match params.str("answer")? {
        "commit" => CloseAnswer::Commit,
        "rollback" => CloseAnswer::Rollback,
        "cancel" => CloseAnswer::Cancel,
        other => return Err(OpError::Failed(anyhow!("unknown answer `{other}`"))),
    };
    let mut tab = open_query_tab(env, params.tx_mode()?, false).await?;
    let results = tab
        .run_script(
            &params.strings("statements")?.join(";\n"),
            ScriptMode::PerStatement(OnError::Stop),
        )
        .await;

    let prompt = match tab.close(None).await? {
        CloseOutcome::NeedsAnswer(prompt) => Some(prompt),
        _ => None,
    };
    let closed = tab.close(Some(answer)).await?;
    let probe = probe_state(env, case).await?;

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: first_error(&results),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| match line {
        "a prompt names the connection and offers Commit, Rollback and Cancel" => Some(Check::new(
            prompt.as_ref().is_some_and(|p| {
                p.connection == env.default_profile().config.name
                    && p.options
                        == [
                            CloseAnswer::Commit,
                            CloseAnswer::Rollback,
                            CloseAnswer::Cancel,
                        ]
            }),
            format!("prompt: {prompt:?}"),
        )),
        "with Rollback the row is not stored" => Some(Check::new(
            answer == CloseAnswer::Rollback
                && closed == CloseOutcome::Closed
                && probe
                    .as_ref()
                    .is_some_and(|p| Some(&p.seen) == p.expected.as_ref()),
            format!("tab {closed:?}; another session sees {probe:?}"),
        )),
        _ => None,
    });
    Ok(outcome)
}
