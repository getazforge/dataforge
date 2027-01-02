//! `sources`: the saved data sources, through the store and the editor the app uses.

use std::io;
use std::path::Path;

use anyhow::{Context, bail, ensure};
use df_core::connection::{
    Asked, ProfileError, ProfileStore, SavedProfile, SecretKind, SourceTest, test_source,
};
use df_core::connection_form::{DataSourceEditor, check_address, ssl_modes};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::Secret;
use serde_json::{Value, json};

use crate::arguments::{NewSource, engine_name};
use crate::table::{line, widths};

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
    let widths = widths(rows.iter().map(|row| row.as_slice()));
    let lines: Vec<String> = rows.iter().map(|row| line(row, &widths)).collect();
    Ok(lines.join("\n"))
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

/// Everything is checked before `prompt` asks for the password.
pub fn add(
    store: &ProfileStore,
    new: NewSource,
    prompt: impl FnOnce(&Asked<'_>) -> io::Result<Secret>,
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
    if let Some(file) = new.root_cert {
        // The one picked, or else the default of the host.
        let source = editor.get(id).context("the new data source is gone")?;
        let mut mode = source.profile.config.ssl_mode.clone();
        let (SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert }) = &mut mode
        else {
            bail!("--root-cert needs the SSL mode verify-ca or verify-full");
        };
        ensure!(
            Path::new(&file).is_file(),
            "there is no file at --root-cert"
        );
        *root_cert = Some(absolute(&file)?.into());
        editor.set_ssl_mode(id, Some(mode))?;
    }
    if server && !new.no_password {
        let asked = Asked {
            kind: SecretKind::Password,
            connection: &new.name,
        };
        let password = prompt(&asked)
            .context("cannot ask for the password (--no-password saves without one)")?;
        // As in the app, an empty one is none.
        if !password.is_empty() {
            editor.set_secret(id, SecretKind::Password, password)?;
        }
    }
    editor.apply(store)?;

    Ok(if json {
        json!({ "added": new.name }).to_string()
    } else {
        format!("Added {}", new.name)
    })
}

/// The data source called `name`.
pub fn saved(store: &ProfileStore, name: &str) -> Result<SavedProfile, ProfileError> {
    let mut saved = store.load_all()?.into_iter();
    saved
        .find(|saved| saved.profile.config.name == name)
        .ok_or_else(|| ProfileError::NotFound(name.to_owned()))
}

/// The app is started in another folder than this command.
fn absolute(file: &str) -> anyhow::Result<String> {
    if file.is_empty() {
        return Ok(String::new());
    }
    let path = std::path::absolute(file)?.into_os_string().into_string();
    path.map_err(|_| anyhow::anyhow!("the path of the file is not valid Unicode"))
}

/// `prompt` asks only for the secrets that are not in the keychain because the user chose so.
pub async fn test(
    store: &ProfileStore,
    name: &str,
    mut prompt: impl FnMut(&Asked<'_>) -> io::Result<Secret>,
    json: bool,
) -> anyhow::Result<String> {
    let saved = saved(store, name)?;
    let tested = store
        .with_secrets(
            &saved,
            |asked| prompt(asked).ok(),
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
