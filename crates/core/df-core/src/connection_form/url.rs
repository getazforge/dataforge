//! Connection URLs: `scheme://[user@]host[:port][/database]`, read in the native or
//! JDBC form and written in the native one.

mod pasted;

use std::net::Ipv6Addr;
use std::str::FromStr;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use super::{ConnectionFields, UrlEngine};
pub use pasted::PastedUrl;

/// Everything but the unreserved characters of RFC 3986 is escaped.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Why a text is not a connection URL DataForge understands. No variant carries the
/// text itself, which may hold a secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UrlError {
    #[error("not a connection URL")]
    NotAUrl,
    #[error("`{0}` URLs are not supported")]
    UnsupportedScheme(String),
    #[error("a password in the URL is not supported")]
    Password,
    #[error("URL parameters are not supported")]
    Parameters,
    #[error("the URL has no host")]
    MissingHost,
    #[error("the host in the URL is not valid")]
    InvalidHost,
    #[error("the port in the URL is not a number from 1 to 65535")]
    InvalidPort,
    #[error("the user name in the URL is not valid")]
    InvalidUser,
    #[error("the database name in the URL is not valid")]
    InvalidDatabase,
    #[error("special characters in the URL's password must be percent-encoded")]
    InvalidPassword,
    #[error("the TLS mode in the URL is not supported")]
    InvalidTlsMode,
}

impl FromStr for ConnectionFields {
    type Err = UrlError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(UrlError::NotAUrl);
        }
        let text = strip_jdbc(text);
        let (scheme, rest) = text.split_once("://").ok_or(UrlError::NotAUrl)?;
        let engine = UrlEngine::from_scheme(scheme)
            .ok_or_else(|| UrlError::UnsupportedScheme(scheme.to_owned()))?;
        let rest = without_defaults(engine, rest);
        if rest.contains(['?', '#']) {
            return Err(UrlError::Parameters);
        }
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (user, host_port) = match authority.rsplit_once('@') {
            Some((user, host_port)) => (Some(parse_user(user)?), host_port),
            None => (None, authority),
        };
        let (host, port) = parse_host_port(host_port)?;
        Ok(Self {
            engine: engine.engine(),
            host,
            port: port.unwrap_or(engine.default_port()),
            database: parse_database(path)?,
            user,
            path: String::new(),
        })
    }
}

impl ConnectionFields {
    /// The native URL of these fields, always with its port. `None` for an engine no
    /// connection URL names.
    pub fn to_url(&self) -> Option<String> {
        let engine = UrlEngine::from_engine(self.engine)?;
        let user = match self.user.as_deref() {
            Some(user) if !user.is_empty() => format!("{}@", escape(user)),
            _ => String::new(),
        };
        let database = match self.database.as_str() {
            "" => String::new(),
            name => format!("/{}", escape(name)),
        };
        Some(format!(
            "{}://{user}{}:{}{database}",
            engine.scheme(),
            write_host(&self.host),
            self.port
        ))
    }
}

/// `rest` without its parameters when they only ask for what DataForge does anyway, as
/// most MongoDB connection strings do.
fn without_defaults(engine: UrlEngine, rest: &str) -> &str {
    match rest.split_once('?') {
        Some((before, parameters))
            if engine == UrlEngine::MongoDb
                && parameters
                    .split('&')
                    .all(|p| matches!(p, "" | "authSource=admin" | "directConnection=true")) =>
        {
            before
        }
        _ => rest,
    }
}

fn strip_jdbc(text: &str) -> &str {
    match text.split_at_checked(5) {
        Some((prefix, rest)) if prefix.eq_ignore_ascii_case("jdbc:") => rest,
        _ => text,
    }
}

fn parse_user(user: &str) -> Result<String, UrlError> {
    if user.contains(':') {
        return Err(UrlError::Password);
    }
    if user.is_empty() || user.contains('@') {
        return Err(UrlError::InvalidUser);
    }
    decode(user).ok_or(UrlError::InvalidUser)
}

fn parse_host_port(text: &str) -> Result<(String, Option<u16>), UrlError> {
    let (host, port) = match text.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed.split_once(']').ok_or(UrlError::InvalidHost)?;
            let port = match after {
                "" => None,
                _ => Some(after.strip_prefix(':').ok_or(UrlError::InvalidHost)?),
            };
            (parse_ipv6(host)?, port)
        }
        None => {
            let (host, port) = match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            };
            if host.is_empty() {
                return Err(UrlError::MissingHost);
            }
            // A comma would be a list of hosts.
            if host.contains(['[', ']', ',']) {
                return Err(UrlError::InvalidHost);
            }
            (decode(host).ok_or(UrlError::InvalidHost)?, port)
        }
    };
    Ok((host, port.map(parse_port).transpose()?))
}

/// The inside of the brackets: an address and, after `%25`, an optional zone.
fn parse_ipv6(text: &str) -> Result<String, UrlError> {
    let (address, zone) = match text.split_once("%25") {
        Some((address, zone)) => (address, Some(zone)),
        None => (text, None),
    };
    if address.parse::<Ipv6Addr>().is_err() {
        return Err(UrlError::InvalidHost);
    }
    match zone {
        None => Ok(address.to_owned()),
        Some(zone) => decode(zone)
            .filter(|zone| !zone.is_empty())
            .map(|zone| format!("{address}%{zone}"))
            .ok_or(UrlError::InvalidHost),
    }
}

fn write_host(host: &str) -> String {
    let (address, zone) = match host.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (host, None),
    };
    if address.parse::<Ipv6Addr>().is_err() {
        return escape(host);
    }
    match zone {
        Some(zone) => format!("[{address}%25{}]", escape(zone)),
        None => format!("[{address}]"),
    }
}

fn parse_port(text: &str) -> Result<u16, UrlError> {
    // `u16::from_str` alone would accept a leading `+`.
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UrlError::InvalidPort);
    }
    match text.parse() {
        Ok(0) | Err(_) => Err(UrlError::InvalidPort),
        Ok(port) => Ok(port),
    }
}

fn parse_database(path: &str) -> Result<String, UrlError> {
    if path.contains(['/', '@']) {
        return Err(UrlError::InvalidDatabase);
    }
    decode(path).ok_or(UrlError::InvalidDatabase)
}

fn escape(text: &str) -> String {
    utf8_percent_encode(text, ESCAPED).to_string()
}

/// `None` for a malformed escape, bytes that are not UTF-8 or a control character.
fn decode(text: &str) -> Option<String> {
    let well_formed = text.split('%').skip(1).all(|after| {
        after
            .as_bytes()
            .get(..2)
            .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    });
    let decoded = percent_decode_str(text).decode_utf8().ok()?;
    (well_formed && !decoded.contains(char::is_control)).then(|| decoded.into_owned())
}

#[cfg(test)]
mod tests;
