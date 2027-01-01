//! `query`: runs statements on a saved data source and prints what they return.

use std::io::Read;

use anyhow::{Context, ensure};
use df_core::ai::AiError;
use df_core::connection::{Environment, ProfileStore, SavedProfile, open_session};
use df_core::query::{HELD_ROWS, Streamed, check_read, split};
use df_core::{CloseAnswer, QueryTab, TxMode};
use df_driver_api::{Engine, Session};
use df_sql::Statement;
use forge_secrets::Secret;

use crate::arguments::{Query, Script};
use crate::console::Console;
use crate::failure::Failure;
use crate::results::Results;
use crate::sources::saved;

/// Everything is checked before the data source is connected to.
pub async fn run(store: &ProfileStore, query: Query, console: Console<'_>) -> Result<(), Failure> {
    let saved = saved(store, &query.source).map_err(anyhow::Error::from)?;
    let script = read(query.script, console.input)?;
    let config = &saved.profile.config;
    let statements = split(config.engine, &script);
    if statements.is_empty() {
        return Err(anyhow::anyhow!("there is no statement to run").into());
    }
    let reading = !query.write || config.read_only;
    if reading {
        let reason = if config.read_only {
            "the data source is read-only"
        } else {
            "--write allows others"
        };
        for statement in &statements {
            check_read(config.engine, statement.text)
                .map_err(|e| Failure::of_statement(&script, statement, &e).because(reason))?;
        }
    } else {
        confirm(store, &query.source, console.type_name)?;
    }

    let mut tab = open(store, saved, reading, console.password).await?;
    let mut results = Results::new(query.style, console.output, console.remarks);
    for statement in &statements {
        run_one(&mut tab, statement, reading, &mut results)
            .await
            .map_err(|e| Failure::of_statement(&script, statement, &e))?;
    }
    if tab.tx_state().is_open() {
        let closed = tab.close(Some(CloseAnswer::Rollback)).await;
        closed.map_err(anyhow::Error::from)?;
        let left = anyhow::anyhow!("the script left its transaction open: it was rolled back");
        return Err(left.into());
    }
    Ok(())
}

pub fn read(script: Script, input: &mut dyn Read) -> anyhow::Result<String> {
    match script {
        Script::Text(text) => Ok(text),
        Script::File(path) => {
            std::fs::read_to_string(&path).with_context(|| format!("cannot read {path}"))
        }
        Script::Input => {
            let mut text = String::new();
            let read = input.read_to_string(&mut text);
            read.context("cannot read standard input")?;
            Ok(text)
        }
    }
}

/// On production the name of the data source has to be typed first.
fn confirm(
    store: &ProfileStore,
    source: &str,
    type_name: &mut dyn FnMut(&str) -> std::io::Result<String>,
) -> anyhow::Result<()> {
    if store.label(source)?.environment != Some(Environment::Production) {
        return Ok(());
    }
    let typed = type_name(source)
        .with_context(|| format!("{source} is a production data source: cannot confirm"))?;
    ensure!(
        typed.trim() == source.trim(),
        "that is not the name of the data source: nothing was run"
    );
    Ok(())
}

pub async fn open(
    store: &ProfileStore,
    mut saved: SavedProfile,
    reading: bool,
    password: &mut dyn FnMut(&str) -> std::io::Result<Secret>,
) -> anyhow::Result<QueryTab> {
    let session = connect(store, &mut saved, reading, password).await?;
    let mut tab = QueryTab::new(session, &saved.profile.config, TxMode::Auto);
    if reading {
        tab.start_reading().await?;
    }
    Ok(tab)
}

/// A session that is read-only on the server when `reading`, where the server can.
pub async fn connect(
    store: &ProfileStore,
    saved: &mut SavedProfile,
    reading: bool,
    password: &mut dyn FnMut(&str) -> std::io::Result<Secret>,
) -> anyhow::Result<Box<dyn Session>> {
    let config = &mut saved.profile.config;
    // SQL Server has no such sessions: there `start_reading` and the checks do it.
    config.read_only = reading && config.engine != Engine::SqlServer;
    let saved = &*saved;
    let session = store
        .with_password(
            saved,
            |profile| password(&profile.config.name).ok(),
            async |secrets| open_session(&saved.profile, &secrets).await,
        )
        .await?;
    Ok(session)
}

async fn run_one(
    tab: &mut QueryTab,
    statement: &Statement<'_>,
    reading: bool,
    results: &mut Results<'_>,
) -> Result<(), AiError> {
    let print = async |rows: &mut dyn df_driver_api::RowStream| results.rows(rows).await;
    let ran = if reading {
        tab.stream_read(statement.text, print).await
    } else {
        let ran = tab.stream_statement(statement.text, print).await;
        ran.map_err(AiError::from)
    };
    for notice in tab.take_notices() {
        results.remark(&format!("notice: {notice}"))?;
    }
    match ran? {
        Streamed::Changed(rows) => results.changed(rows).await?,
        Streamed::Rows { cut: true, .. } => {
            results.remark(&format!(
                "warning: only the first {HELD_ROWS} rows are shown"
            ))?;
        }
        Streamed::Rows { cut: false, .. } => {}
    }
    Ok(())
}
