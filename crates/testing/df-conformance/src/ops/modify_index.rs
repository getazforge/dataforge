//! `modify_index`: change an index, through the confirmation of its script.

use df_core::{ConfirmAnswer, Explorer, ScriptConfirmation, TxMode};
use df_driver_api::Engine;

use super::{OpOutcome, OpResult, Params, first_error, open_query_tab, open_session, split_table};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, _case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["index", "set"])?;
    let (schema, name) = split_table(params.str("index")?)?;
    let set = params.mapping("set")?;
    set.only(&["unique"])?;
    let unique = set.bool("unique", false)?;

    let mut explorer = Explorer::new(open_session(env, None).await?);
    let index = explorer.index(schema, name).await?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let run = ScriptConfirmation::modify_index(Engine::Postgres, &index, unique)?
        .answer(ConfirmAnswer::Run, &mut tab)
        .await;

    Ok(OpOutcome {
        error: run.as_ref().and_then(first_error),
        sent: tab.take_sent(),
        ..OpOutcome::default()
    })
}
