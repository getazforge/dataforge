//! `modify_view`: change a view's comment and query, through the confirmation of its
//! script.

use df_core::{ConfirmAnswer, Explorer, ScriptConfirmation, TxMode, TxState, ViewChange};
use df_driver_api::Engine;

use super::{
    Check, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session, report_checks,
    script_of, split_table,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["view", "set"])?;
    let (schema, name) = split_table(params.str("view")?)?;
    let set = params.mapping("set")?;
    set.only(&["comment", "source"])?;
    let change = ViewChange {
        comment: set.opt_str("comment")?.map(str::to_owned),
        source: set.opt_str("source")?.map(str::to_owned),
    };

    let mut explorer = Explorer::new(open_session(env, None).await?);
    let view = explorer.view(schema, name).await?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let confirmation = ScriptConfirmation::modify_view(Engine::Postgres, &view, &change)?;
    let shown = confirmation.script().to_owned();
    let run = confirmation.answer(ConfirmAnswer::Run, &mut tab).await;
    let sent = tab.take_sent();
    let applied = script_of(&sent);
    let code = run
        .as_ref()
        .and_then(|run| run.first_error())
        .and_then(|err| err.driver_error())
        .and_then(|err| err.code.clone());

    let report = report_checks(case, |line| match line {
        "the error stays visible in the dialog and the edit buffer is kept" => {
            // The dialog has what it needs to show the error and offer a retry: the
            // server's code, the script that failed, the user's query and a usable tab.
            let kept = change.source.as_deref() == set.opt_str("source").ok().flatten();
            let again = ScriptConfirmation::modify_view(Engine::Postgres, &view, &change);
            let idle = tab.tx_state() == TxState::Idle;
            Some(Check::new(
                code == case.expect.error
                    && applied == shown
                    && kept
                    && again.as_ref().is_ok_and(|again| again.script() == shown)
                    && idle,
                format!(
                    "code: {code:?}; shown: {shown:?}; applied: {applied:?}; source kept: {:?}; \
                     tab idle: {idle}",
                    change.source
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
