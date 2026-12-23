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
//!
//! A data source behind an SSH bastion has, after `tls`, one line for each member of
//! its [`SshConfig`]: `ssh-host`, `ssh-port`, `ssh-user`, `ssh-key-file` and
//! `ssh-known-hosts`.

use std::path::PathBuf;

use df_driver_api::SslMode;
use forge_ssh::SshConfig;

use super::draft::free_name;
use super::{ConnectionFields, DataSourceDraft};
use crate::connection::ConnectionProfile;

/// The first line of a copied data source, by which a paste recognises it.
const MARKER: &str = "# DataForge data source";

/// The clipboard text of a data source. Only the profile's configuration and bastion
/// are read, so neither the password nor its secret reference can reach it. `None` for
/// an engine that has no connection URL, and for a bastion that [`ssh_lines`] cannot
/// write.
pub fn copy_data_source(profile: &ConnectionProfile) -> Option<String> {
    let config = &profile.config;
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
    let ssh = match &profile.ssh {
        Some(ssh) => ssh_lines(ssh)?,
        None => String::new(),
    };
    Some(format!(
        "{MARKER}\nname: {name}\nengine: {}\nurl: {url}\ntls: {tls}\n{ssh}read-only: {}\n",
        config.engine, config.read_only
    ))
}

/// The lines of a bastion. `None` when a member would not paste back as it is: a path
/// that is not UTF-8, an empty value or a line break.
fn ssh_lines(ssh: &SshConfig) -> Option<String> {
    let SshConfig {
        host,
        port,
        user,
        key_file,
        known_hosts,
    } = ssh;
    let (key_file, known_hosts) = (key_file.to_str()?, known_hosts.to_str()?);
    let writable = [host, user, key_file, known_hosts]
        .iter()
        .all(|value| !value.is_empty() && !value.contains(['\r', '\n']));
    writable.then(|| {
        format!(
            "ssh-host: {host}\nssh-port: {port}\nssh-user: {user}\n\
             ssh-key-file: {key_file}\nssh-known-hosts: {known_hosts}\n"
        )
    })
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
    let mut lines = text.lines().peekable();
    if lines.next()? != MARKER {
        return None;
    }
    let name = value(&mut lines, "name")?;
    let engine = value(&mut lines, "engine")?;
    let fields: ConnectionFields = value(&mut lines, "url")?.parse().ok()?;
    let ssl_mode = value(&mut lines, "tls")?.parse().ok()?;
    let ssh = match lines.peek()?.starts_with("ssh-") {
        true => Some(parse_ssh(&mut lines)?),
        false => None,
    };
    let read_only = value(&mut lines, "read-only")?.parse().ok()?;
    if lines.next().is_some() || name.is_empty() || engine != fields.engine.to_string() {
        return None;
    }
    Some(DataSourceDraft {
        name: name.to_owned(),
        fields,
        read_only,
        ssl_mode,
        ssh,
    })
}

/// The value of the next line, when that line is `key`'s.
fn value<'a>(lines: &mut impl Iterator<Item = &'a str>, key: &str) -> Option<&'a str> {
    lines.next()?.strip_prefix(key)?.strip_prefix(": ")
}

/// The bastion in the next lines, which must be all of its members, none of them empty.
fn parse_ssh<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Option<SshConfig> {
    let mut member = |key| value(lines, key).filter(|value| !value.is_empty());
    let host = member("ssh-host")?.to_owned();
    let port = member("ssh-port")?;
    // `u16::from_str` alone would accept a leading `+`.
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(SshConfig {
        host,
        port: port.parse().ok()?,
        user: member("ssh-user")?.to_owned(),
        key_file: PathBuf::from(member("ssh-key-file")?),
        known_hosts: PathBuf::from(member("ssh-known-hosts")?),
    })
}

#[cfg(test)]
mod tests;
