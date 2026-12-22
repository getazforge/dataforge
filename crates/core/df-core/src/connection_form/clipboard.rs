//! The clipboard text of a data source, and what a paste into the explorer offers.
//!
//! ```text
//! # DataForge data source
//! name: pg-a
//! engine: PostgreSQL
//! url: postgres://audit@127.0.0.1:55432/shop
//! read-only: false
//! ```

use df_driver_api::ConnectionConfig;

use super::{ConnectionFields, DataSourceDraft, UrlEngine};

/// The first line of a copied data source, by which a paste recognises it.
const MARKER: &str = "# DataForge data source";

/// The clipboard text of a data source. It is built from the configuration alone, so
/// neither the password nor its secret reference can reach it. `None` for an engine
/// that has no connection URL.
pub fn copy_data_source(config: &ConnectionConfig) -> Option<String> {
    let fields = ConnectionFields {
        engine: UrlEngine::from_engine(config.engine)?,
        host: config.host.clone(),
        port: config.port,
        database: config.database.clone(),
        user: config.user.clone(),
    };
    // A line break in the name would start a line of its own.
    let name = config.name.replace(char::is_control, " ");
    Some(format!(
        "{MARKER}\nname: {name}\nengine: {}\nurl: {}\nread-only: {}\n",
        config.engine,
        fields.to_url(),
        config.read_only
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
    let read_only = value("read-only")?.parse().ok()?;
    if lines.next().is_some() || name.is_empty() || engine != fields.engine.engine().to_string() {
        return None;
    }
    Some(DataSourceDraft {
        name: name.to_owned(),
        fields,
        read_only,
    })
}

/// `name`, or else the first of `name [2]`, `name [3]`, … that is not taken.
fn free_name(name: String, taken: &[&str]) -> String {
    if !taken.contains(&name.as_str()) {
        return name;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{name} [{n}]");
        if !taken.contains(&candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests;
