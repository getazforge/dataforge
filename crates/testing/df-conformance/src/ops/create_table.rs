//! `create_table`: create a table from its design, through its confirmation.

use df_core::{
    Column, ConfirmAnswer, ForeignKey, Index, ScriptConfirmation, TableDesign, TableKey, TxMode,
};
use df_driver_api::ConnectionConfig;

use super::{OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, table_of};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, _case: &Case, params: &Params<'_>) -> OpResult {
    let config = env.default_profile().config;
    let design = design(&config, params)?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;

    let run = ScriptConfirmation::create_table(config.engine, &design)?
        .answer(ConfirmAnswer::Run, &mut tab)
        .await;

    Ok(OpOutcome {
        error: run.as_ref().and_then(first_error),
        sent: tab.take_sent(),
        ..OpOutcome::default()
    })
}

fn design(config: &ConnectionConfig, params: &Params<'_>) -> Result<TableDesign, OpError> {
    params.only(&[
        "table",
        "columns",
        "primary_key",
        "foreign_keys",
        "indexes",
        "checks",
    ])?;
    let (schema, table) = table_of(config, params.str("table")?)?;
    Ok(TableDesign {
        schema: schema.to_owned(),
        table: table.to_owned(),
        columns: items(params, "columns", column)?,
        primary_key: TableKey::unnamed(names(params, "primary_key")?),
        unique_keys: Vec::new(),
        foreign_keys: items(params, "foreign_keys", |key| foreign_key(config, key))?,
        checks: items(params, "checks", check)?,
        indexes: items(params, "indexes", index)?,
        constraints: Vec::new(),
    })
}

/// A list of mappings the case may leave out.
fn items<T>(
    params: &Params<'_>,
    key: &str,
    read: impl Fn(&Params<'_>) -> Result<T, OpError>,
) -> Result<Vec<T>, OpError> {
    if params.is_unset(key) {
        return Ok(Vec::new());
    }
    params.list(key)?.iter().map(read).collect()
}

fn names(params: &Params<'_>, key: &str) -> Result<Vec<String>, OpError> {
    Ok(params
        .strings(key)?
        .into_iter()
        .map(str::to_owned)
        .collect())
}

pub(super) fn column(params: &Params<'_>) -> Result<Column, OpError> {
    params.only(&["name", "type", "not_null"])?;
    Ok(Column {
        name: params.str("name")?.to_owned(),
        data_type: params.str("type")?.to_owned(),
        not_null: params.bool("not_null", false)?,
    })
}

fn foreign_key(config: &ConnectionConfig, params: &Params<'_>) -> Result<ForeignKey, OpError> {
    params.only(&["columns", "references", "ref_columns"])?;
    let (schema, table) = table_of(config, params.str("references")?)?;
    Ok(ForeignKey {
        columns: names(params, "columns")?,
        ref_schema: schema.to_owned(),
        ref_table: table.to_owned(),
        ref_columns: names(params, "ref_columns")?,
        ..ForeignKey::default()
    })
}

fn index(params: &Params<'_>) -> Result<Index, OpError> {
    params.only(&["name", "columns"])?;
    Ok(Index {
        name: params.str("name")?.to_owned(),
        columns: names(params, "columns")?,
        unique: false,
    })
}

fn check(params: &Params<'_>) -> Result<String, OpError> {
    params.only(&["expression"])?;
    Ok(params.str("expression")?.to_owned())
}
