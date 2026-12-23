//! `drop_object`: drop a table from the tree, through its confirmation.

use df_core::{ConfirmAnswer, DbObject, ObjectAction, TxMode};
use df_driver_api::Engine;

use super::{Check, OpOutcome, OpResult, Params, open_query_tab, report_checks, split_table};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["object", "if_exists", "cascade", "confirm"])?;
    let (schema, table) = split_table(params.str("object")?)?;
    let action = ObjectAction::Drop {
        object: DbObject::Table {
            schema: schema.to_owned(),
            name: table.to_owned(),
        },
        if_exists: params.bool("if_exists", false)?,
        cascade: params.bool("cascade", false)?,
    };
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;

    // First the user looks at the statement and cancels.
    let confirmation = action.preview(Engine::Postgres)?;
    let shown = confirmation.statement().to_owned();
    let cancelled = confirmation.answer(ConfirmAnswer::Cancel, &mut tab).await;
    let sent_on_cancel = tab.take_sent();

    let mut outcome = OpOutcome::default();
    if params.bool("confirm", true)? {
        let result = action
            .preview(Engine::Postgres)?
            .answer(ConfirmAnswer::Run, &mut tab)
            .await;
        outcome.error = result.and_then(|r| r.outcome.err().map(|e| e.to_string()));
    }
    let sent_on_confirm = tab.take_sent();

    outcome.report = report_checks(case, |line| match line {
        "the confirmation shows the statement before it runs; Cancel sends nothing" => {
            Some(Check::new(
                cancelled.is_none()
                    && sent_on_cancel.is_empty()
                    && sent_on_confirm == [shown.as_str()],
                format!(
                    "shown: {shown:?}; sent on Cancel: {sent_on_cancel:?}; on confirm: {sent_on_confirm:?}"
                ),
            ))
        }
        _ => None,
    });
    outcome.sent = [sent_on_cancel, sent_on_confirm].concat();
    Ok(outcome)
}
