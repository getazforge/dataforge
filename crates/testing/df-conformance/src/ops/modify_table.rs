//! `modify_table`: change an existing table, through the confirmation of its script.

use anyhow::anyhow;
use df_core::{ConfirmAnswer, ScriptConfirmation, TableChange, TxMode};

use super::create_table::column;
use super::{
    OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session, table_of,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, _case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "changes"])?;
    let config = env.default_profile().config;
    let engine = config.engine;
    let (schema, table) = table_of(&config, params.str("table")?)?;
    // Every change is read before anything is sent.
    let changes = params
        .list("changes")?
        .iter()
        .map(change)
        .collect::<Result<Vec<_>, _>>()?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;

    // The script is built from what a second session reads, so `sent` holds only its run.
    let mut catalog = open_session(env, None).await?;
    let confirmation =
        ScriptConfirmation::modify_table_on(engine, catalog.as_mut(), schema, table, &changes)
            .await?;
    let run = confirmation.answer(ConfirmAnswer::Run, &mut tab).await;

    Ok(OpOutcome {
        error: run.as_ref().and_then(first_error),
        sent: tab.take_sent(),
        ..OpOutcome::default()
    })
}

fn change(item: &Params<'_>) -> Result<TableChange, OpError> {
    let (kind, value) = item.entry()?;
    let fields = || {
        value
            .as_mapping()
            .map(Params::new)
            .ok_or_else(|| OpError::Failed(anyhow!("change `{kind}` should be a mapping")))
    };
    match kind {
        "rename_column" => {
            let params = fields()?;
            params.only(&["from", "to"])?;
            Ok(TableChange::RenameColumn {
                name: params.str("from")?.to_owned(),
                new_name: params.str("to")?.to_owned(),
            })
        }
        "add_column" => Ok(TableChange::AddColumn(column(&fields()?)?)),
        "retype_column" => {
            let params = fields()?;
            params.only(&["name", "type"])?;
            Ok(TableChange::RetypeColumn {
                name: params.str("name")?.to_owned(),
                data_type: params.str("type")?.to_owned(),
            })
        }
        "drop_column" => Ok(TableChange::DropColumn {
            name: value
                .as_str()
                .ok_or_else(|| OpError::Failed(anyhow!("`drop_column` should be a column name")))?
                .to_owned(),
        }),
        "add_constraint" => {
            let params = fields()?;
            params.only(&["check"])?;
            Ok(TableChange::AddCheck {
                expression: params.str("check")?.to_owned(),
            })
        }
        other => Err(OpError::Failed(anyhow!("unknown table change `{other}`"))),
    }
}
