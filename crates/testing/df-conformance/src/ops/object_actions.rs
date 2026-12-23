//! `object_actions`: truncate and rename tables, confirming each statement.

use df_core::{ConfirmAnswer, DbObject, ObjectAction, TxMode};
use df_driver_api::Engine;

use super::{OpError, OpOutcome, OpResult, Params, open_query_tab, split_table};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, _case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["steps"])?;
    // Every step is read before the first one runs.
    let actions = params
        .list("steps")?
        .iter()
        .map(action)
        .collect::<Result<Vec<_>, _>>()?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;

    let mut outcome = OpOutcome::default();
    for action in actions {
        let result = action
            .preview(Engine::Postgres)?
            .answer(ConfirmAnswer::Run, &mut tab)
            .await;
        outcome.error = result.and_then(|r| r.outcome.err().map(|e| e.to_string()));
        if outcome.error.is_some() {
            break;
        }
    }
    outcome.sent = tab.take_sent();
    Ok(outcome)
}

fn action(step: &Params<'_>) -> Result<ObjectAction, OpError> {
    let (kind, params) = step.tagged()?;
    let target = || -> Result<(String, String), OpError> {
        let (schema, table) = split_table(params.str("table")?)?;
        Ok((schema.to_owned(), table.to_owned()))
    };
    match kind {
        "truncate" => {
            params.only(&["table", "restart_identity"])?;
            let (schema, table) = target()?;
            Ok(ObjectAction::Truncate {
                schema,
                table,
                restart_identity: params.bool("restart_identity", false)?,
            })
        }
        "rename" => {
            params.only(&["table", "to"])?;
            let (schema, table) = target()?;
            Ok(ObjectAction::Rename {
                object: DbObject::Table {
                    schema,
                    name: table,
                },
                new_name: params.str("to")?.to_owned(),
            })
        }
        other => Err(OpError::Pending(format!(
            "step `{other}` is not implemented yet"
        ))),
    }
}
