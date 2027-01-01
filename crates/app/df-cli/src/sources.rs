//! `sources`: the saved data sources, through the store and the editor the app uses.

use std::io;

use anyhow::{Context, ensure};
use df_core::connection::{ProfileError, ProfileStore, SourceTest, test_source};
use df_core::connection_form::{DataSourceEditor, check_address, ssl_modes};
use df_driver_api::{ConnectionConfig, Engine};
use forge_secrets::Secret;
use serde_json::{Value, json};

use crate::arguments::{NewSource, engine_name};

const COLUMNS: [&str; 6] = ["name", "engine", "host", "port", "database", "user"];

pub fn list(store: &ProfileStore, json: bool) -> anyhow::Result<String> {
    let saved = store.load_all()?;
    let configs = saved.iter().map(|saved| &saved.profile.config);
    if json {
        let sources: Vec<Value> = configs.map(described).collect();
        return Ok(json!({ "sources": sources }).to_string());
    }
    let mut rows = vec![COLUMNS.map(str::to_uppercase)];
    rows.extend(configs.map(cells));
    Ok(table(&rows))
}

/// What a source does not have is `null`.
fn described(config: &ConnectionConfig) -> Value {
    let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    json!({
        "name": config.name,
        "engine": engine_name(config.engine),
        "host": text(&config.host),
        "port": (config.port != 0).then_some(config.port),
        "database": text(&config.database),
        "user": config.user,
    })
}

/// [`described`], as text.
fn cells(config: &ConnectionConfig) -> [String; COLUMNS.len()] {
    let described = described(config);
    COLUMNS.map(|column| match &described[column] {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    })
}

/// The rows as lines, each column as wide as its longest cell.
fn table(rows: &[[String; COLUMNS.len()]]) -> String {
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
    let widths: [usize; COLUMNS.len()] = std::array::from_fn(|at| width(at).unwrap_or(0));
    let line = |row: &[String; COLUMNS.len()]| {
        let cells = row.iter().zip(widths);
        let padded: Vec<String> = cells
            .map(|(cell, width)| format!("{cell:width$}"))
            .collect();
        padded.join("  ").trim_end().to_owned()
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Everything is checked before `prompt` asks for the password.
pub fn add(
    store: &ProfileStore,
    new: NewSource,
    prompt: impl FnOnce(&str) -> io::Result<Secret>,
    json: bool,
) -> anyhow::Result<String> {
    let engine = new.driver.engine;
    let server = engine != Engine::Sqlite;
    let of_a_server = new.host.is_some() || new.port.is_some() || new.user.is_some();
    ensure!(server || !of_a_server, "SQLite has no host, port or user");
    if let Some(mode) = &new.ssl_mode {
        let has_it = ssl_modes(engine).contains(mode);
        ensure!(has_it, "the {engine} driver has no SSL mode `{mode}`");
    }

    let mut editor = DataSourceEditor::load(store)?;
    let id = editor.create(new.driver);
    editor.rename(id, &new.name)?;
    let mut saved = editor
        .get(id)
        .context("the new data source is gone")?
        .clone();
    let config = &mut saved.profile.config;
    if let Some(host) = new.host {
        config.host = host;
    }
    if let Some(port) = new.port {
        config.port = port;
    }
    if let Some(database) = new.database {
        config.database = if server {
            database
        } else {
            absolute(&database)?
        };
    }
    config.user = new.user.filter(|user| !user.is_empty());
    check_address(engine, &config.host, &config.database)?;
    editor.edit(id, saved)?;
    if new.ssl_mode.is_some() {
        editor.set_ssl_mode(id, new.ssl_mode)?;
    }
    if server && !new.no_password {
        let password = prompt(&new.name)
            .context("cannot ask for the password (--no-password saves without one)")?;
        // As in the app, an empty one is none.
        if !password.is_empty() {
            editor.set_password(id, password)?;
        }
    }
    editor.apply(store)?;

    Ok(if json {
        json!({ "added": new.name }).to_string()
    } else {
        format!("Added {}", new.name)
    })
}

/// The app is started in another folder than this command.
fn absolute(file: &str) -> anyhow::Result<String> {
    if file.is_empty() {
        return Ok(String::new());
    }
    let path = std::path::absolute(file)?.into_os_string().into_string();
    path.map_err(|_| anyhow::anyhow!("the path of the file is not valid Unicode"))
}

/// `prompt` asks only for a password that is not in the keychain because the user chose so.
pub async fn test(
    store: &ProfileStore,
    name: &str,
    prompt: impl FnOnce(&str) -> io::Result<Secret>,
    json: bool,
) -> anyhow::Result<String> {
    let mut saved = store.load_all()?.into_iter();
    let saved = saved
        .find(|saved| saved.profile.config.name == name)
        .ok_or_else(|| ProfileError::NotFound(name.to_owned()))?;
    let tested = store
        .with_password(
            &saved,
            |profile| prompt(&profile.config.name).ok(),
            async |secrets| test_source(&saved.profile, &secrets).await,
        )
        .await?;
    Ok(if json {
        serde_json::to_string(&tested)?
    } else {
        outcome(&tested)
    })
}

fn outcome(tested: &SourceTest) -> String {
    let encrypted = match tested.encrypted {
        Some(true) => "encrypted",
        Some(false) => "not encrypted",
        None => "no server",
    };
    let tunnel = if tested.ssh_tunnel {
        ", through an SSH tunnel"
    } else {
        ""
    };
    let SourceTest {
        product, version, ..
    } = tested;
    format!("{product} {version}\n{encrypted}{tunnel}")
}
