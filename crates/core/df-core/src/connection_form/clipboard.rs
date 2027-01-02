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
//! `tls: verify-ca` and `tls: verify-full` are followed by `tls-root-cert`, the path of the
//! CA file, when the data source has one.
//!
//! A data source behind an SSH bastion has, after `tls`, one line for each member of
//! its [`SshConfig`]: `ssh-host`, `ssh-port`, `ssh-user`, `ssh-key-file` and
//! `ssh-known-hosts`. One that takes a password or the SSH agent has `ssh-auth: password` or
//! `ssh-auth: agent` instead of the key file. Neither the password nor a passphrase is there.
//!
//! Each driver property has, before `read-only`, a line `property: name=value`.

use std::iter::Peekable;
use std::path::{Path, PathBuf};

use df_driver_api::{Properties, SslMode};
use forge_ssh::{SshAuth, SshConfig};

use super::draft::free_name;
use super::{ConnectionFields, DataSourceDraft};
use crate::connection::ConnectionProfile;
use crate::driver_properties;

/// The first line of a copied data source, by which a paste recognises it.
const MARKER: &str = "# DataForge data source";

/// The line of a bastion that takes a password.
const SSH_PASSWORD: &str = "ssh-auth: password";

/// The line of one entered with the keys of the SSH agent.
const SSH_AGENT: &str = "ssh-auth: agent";

/// The clipboard text of a data source. Only the profile's configuration and bastion
/// are read, so no password or passphrase, nor its secret reference, can reach it. A trusted
/// certificate is left out: the user trusts one by its dialog alone. `None` for
/// an engine that has no connection URL, and for a CA file, a bastion or a property that
/// [`root_cert_line`], [`ssh_lines`] or [`property_lines`] cannot write.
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
    let tls = &config.ssl_mode;
    let root_cert = match tls {
        SslMode::VerifyCa {
            root_cert: Some(path),
        }
        | SslMode::VerifyFull {
            root_cert: Some(path),
        } => root_cert_line(path)?,
        _ => String::new(),
    };
    let ssh = match &profile.ssh {
        Some(ssh) => ssh_lines(&ssh.server)?,
        None => String::new(),
    };
    let properties = property_lines(&config.properties)?;
    Some(format!(
        "{MARKER}\nname: {name}\nengine: {}\nurl: {url}\ntls: {tls}\n{root_cert}{ssh}{properties}read-only: {}\n",
        config.engine, config.read_only
    ))
}

/// The line of a CA file, which has to paste back as it is, like a member of a bastion.
fn root_cert_line(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    writable(path).then(|| format!("tls-root-cert: {path}\n"))
}

/// Whether `value` reads back from its line.
fn writable(value: &str) -> bool {
    !value.is_empty() && !value.contains(['\r', '\n'])
}

/// The lines of a bastion. `None` when a member would not paste back as it is: a path
/// that is not UTF-8, an empty value or a line break.
fn ssh_lines(ssh: &SshConfig) -> Option<String> {
    let SshConfig {
        host,
        port,
        user,
        auth,
        known_hosts,
    } = ssh;
    let known_hosts = known_hosts.to_str()?;
    let auth = match auth {
        SshAuth::KeyFile(path) => {
            let path = path.to_str().filter(|path| writable(path))?;
            format!("ssh-key-file: {path}")
        }
        SshAuth::Password => SSH_PASSWORD.to_owned(),
        SshAuth::Agent => SSH_AGENT.to_owned(),
    };
    let all_writable = [host.as_str(), user, known_hosts].into_iter().all(writable);
    all_writable.then(|| {
        format!(
            "ssh-host: {host}\nssh-port: {port}\nssh-user: {user}\n\
             {auth}\nssh-known-hosts: {known_hosts}\n"
        )
    })
}

/// The lines of the driver properties. `None` when one would not paste back as it is.
fn property_lines(properties: &[(String, String)]) -> Option<String> {
    let line = |(name, value): &(String, String)| {
        let all_writable = writable(name) && !name.contains('=') && writable(value);
        all_writable.then(|| format!("property: {name}={value}\n"))
    };
    properties.iter().map(line).collect()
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
    let mut ssl_mode = value(&mut lines, "tls")?.parse().ok()?;
    if let SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } = &mut ssl_mode
        && lines.peek()?.starts_with("tls-root-cert")
    {
        let path = value(&mut lines, "tls-root-cert").filter(|path| !path.is_empty())?;
        *root_cert = Some(PathBuf::from(path));
    }
    let ssh = match lines.peek()?.starts_with("ssh-") {
        true => Some(parse_ssh(&mut lines)?),
        false => None,
    };
    let mut properties = Vec::new();
    while lines.peek()?.starts_with("property:") {
        let (name, value) = value(&mut lines, "property")?.split_once('=')?;
        properties.push((name.to_owned(), value.to_owned()));
    }
    // What the form would refuse is not offered either.
    Properties::check(driver_properties(fields.engine), &properties).ok()?;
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
        properties,
    })
}

/// The value of the next line, when that line is `key`'s.
fn value<'a>(lines: &mut impl Iterator<Item = &'a str>, key: &str) -> Option<&'a str> {
    lines.next()?.strip_prefix(key)?.strip_prefix(": ")
}

/// The bastion in the next lines, which must be all of its members, none of them empty.
fn parse_ssh<'a>(lines: &mut Peekable<impl Iterator<Item = &'a str>>) -> Option<SshConfig> {
    let host = member(lines, "ssh-host")?.to_owned();
    let port = member(lines, "ssh-port")?;
    // `u16::from_str` alone would accept a leading `+`.
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(SshConfig {
        host,
        port: port.parse().ok()?,
        user: member(lines, "ssh-user")?.to_owned(),
        auth: match lines.next_if(|line| [SSH_PASSWORD, SSH_AGENT].contains(line)) {
            Some(SSH_PASSWORD) => SshAuth::Password,
            Some(_) => SshAuth::Agent,
            None => SshAuth::KeyFile(member(lines, "ssh-key-file")?.into()),
        },
        known_hosts: member(lines, "ssh-known-hosts")?.into(),
    })
}

/// [`value`], unless it is empty.
fn member<'a>(lines: &mut impl Iterator<Item = &'a str>, key: &str) -> Option<&'a str> {
    value(lines, key).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests;
