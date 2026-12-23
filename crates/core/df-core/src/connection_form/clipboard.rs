//! The clipboard text of a data source, and what a paste into the explorer offers.
//!
//! ```text
//! # DataForge data source
//! name: pg-a
//! engine: PostgreSQL
//! url: postgres://audit@127.0.0.1:55432/shop
//! tls: disable
//! read-only: false
//! ```

use df_driver_api::{ConnectionConfig, SslMode};

use super::draft::free_name;
use super::{ConnectionFields, DataSourceDraft};

/// The first line of a copied data source, by which a paste recognises it.
const MARKER: &str = "# DataForge data source";

/// The clipboard text of a data source. It is built from the configuration alone, so
/// neither the password nor its secret reference can reach it. `None` for an engine
/// that has no connection URL.
pub fn copy_data_source(config: &ConnectionConfig) -> Option<String> {
    let fields = ConnectionFields {
        engine: config.engine,
        host: config.host.clone(),
        port: config.port,
        database: config.database.clone(),
        user: config.user.clone(),
        path: String::new(),
    };
    let url = fields.to_url()?;
    // A line break in the name would start a line of its own.
    let name = config.name.replace(char::is_control, " ");
    // The names `SslMode::from_str` reads back.
    let tls = match config.ssl_mode {
        SslMode::Disable => "disable",
        SslMode::Require => "require",
    };
    Some(format!(
        "{MARKER}\nname: {name}\nengine: {}\nurl: {url}\ntls: {tls}\nread-only: {}\n",
        config.engine, config.read_only
    ))
}

/// What pasting `text` into the explorer offers: a draft when it is a copied data
/// source or a connection URL, nothing otherwise. A copy keeps its name unless one of
/// the `taken` names has it.
pub fn draft_from_clipboard(text: &str, taken: &[&str]) -> Option<DataSourceDraft> {
    match parse_copy(text) {
        Some(mut draft) => {
            draft.name = free_name(draft.name, taken);
            Some(draft)
        }
        None => DataSourceDraft::from_url(text).ok(),
    }
}

/// The data source in `text`, when it is exactly what [`copy_data_source`] writes,
/// with either kind of line ending.
fn parse_copy(text: &str) -> Option<DataSourceDraft> {
    let mut lines = text.lines();
    if lines.next()? != MARKER {
        return None;
    }
    let mut value = |key: &str| lines.next()?.strip_prefix(key)?.strip_prefix(": ");
    let name = value("name")?;
    let engine = value("engine")?;
    let fields: ConnectionFields = value("url")?.parse().ok()?;
    let ssl_mode = value("tls")?.parse().ok()?;
    let read_only = value("read-only")?.parse().ok()?;
    if lines.next().is_some() || name.is_empty() || engine != fields.engine.to_string() {
        return None;
    }
    Some(DataSourceDraft {
        name: name.to_owned(),
        fields,
        read_only,
        ssl_mode,
    })
}

#[cfg(test)]
mod tests;
