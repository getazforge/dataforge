//! A connection URI as people keep them, with its password and TLS mode, read once to fill
//! a form. [`ConnectionFields`]' own parser refuses both, since what it reads is shown and
//! copied.

use std::path::PathBuf;

use df_driver_api::{Engine, SslMode};
use forge_secrets::Secret;

use super::{UrlError, decode, parse_database, parse_host_port, strip_jdbc};
use crate::connection_form::{ConnectionFields, UrlEngine, default_ssl_mode};

/// What a pasted connection URI says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastedUrl {
    /// SQLite's file is in `path`.
    pub fields: ConnectionFields,
    pub password: Option<Secret>,
    /// `None` when the URI leaves it to the default of its host.
    pub ssl_mode: Option<SslMode>,
}

impl PastedUrl {
    /// `None` for a text that is no URI, such as a host name.
    pub fn read(text: &str) -> Option<Result<Self, UrlError>> {
        let text = strip_jdbc(text.trim());
        if let Some(rest) = strip_scheme(text, "sqlite:") {
            return Some(sqlite(rest));
        }
        let (scheme, rest) = text.split_once("://")?;
        Some(server(scheme, rest))
    }
}

fn strip_scheme<'a>(text: &'a str, scheme: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(scheme.len())?;
    start.eq_ignore_ascii_case(scheme).then_some(rest)
}

/// `sqlite:file`, `sqlite://file` or, for an absolute path, `sqlite:///file`.
fn sqlite(rest: &str) -> Result<PastedUrl, UrlError> {
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let path = rest.split_once('?').map_or(rest, |(path, _)| path);
    let path = decode(path).filter(|path| !path.is_empty());
    Ok(PastedUrl {
        fields: ConnectionFields {
            engine: Engine::Sqlite,
            host: String::new(),
            port: 0,
            database: String::new(),
            user: None,
            path: path.ok_or(UrlError::InvalidDatabase)?,
        },
        password: None,
        ssl_mode: None,
    })
}

fn server(scheme: &str, rest: &str) -> Result<PastedUrl, UrlError> {
    // What is no scheme may be a secret, and the next error names the scheme.
    let is_scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    if !scheme.chars().all(is_scheme) || rest.contains(char::is_whitespace) {
        return Err(UrlError::NotAUrl);
    }
    let (engine, default_port) = engine(scheme)?;
    let (address, parameters) = split_parameters(engine, rest)?;
    let (authority, path) = address.split_once('/').unwrap_or((address, ""));
    let (user_info, host_port) = match authority.rsplit_once('@') {
        Some((user_info, host_port)) => (user_info, host_port),
        None => ("", authority),
    };
    let (user, password) = match user_info.split_once(':') {
        Some((user, password)) => (user, Some(password)),
        None => (user_info, None),
    };
    let password = password.map(|password| decode(password).ok_or(UrlError::InvalidPassword));
    let (host, port) = parse_host_port(host_port)?;
    let mut found = Parameters {
        user: decode(user).ok_or(UrlError::InvalidUser)?,
        password: Secret::new(password.transpose()?.unwrap_or_default()),
        database: parse_database(path)?,
        encrypted: scheme.eq_ignore_ascii_case("rediss").then_some(true),
        ..Parameters::default()
    };
    for (name, value) in parameters {
        found.read(&name, value)?;
    }
    let ssl_mode = found.ssl_mode(engine, &host);
    Ok(PastedUrl {
        fields: ConnectionFields {
            engine,
            host,
            port: port.unwrap_or(default_port),
            database: found.database,
            user: (!found.user.is_empty()).then_some(found.user),
            path: String::new(),
        },
        password: (!found.password.is_empty()).then_some(found.password),
        ssl_mode,
    })
}

/// The engine of a scheme, and the port its servers listen on.
fn engine(scheme: &str) -> Result<(Engine, u16), UrlError> {
    if let Some(engine) = UrlEngine::from_scheme(scheme) {
        return Ok((engine.engine(), engine.default_port()));
    }
    match scheme.to_ascii_lowercase().as_str() {
        "sqlserver" => Ok((Engine::SqlServer, 1433)),
        "redis" | "rediss" => Ok((Engine::Redis, 6379)),
        _ => Err(UrlError::UnsupportedScheme(scheme.to_owned())),
    }
}

type NameAndValue = (String, String);

/// The address, and the parameters after it: `?a=b&c=d`, or SQL Server's `;a=b;c=d`.
fn split_parameters(engine: Engine, rest: &str) -> Result<(&str, Vec<NameAndValue>), UrlError> {
    let is_start = |c| matches!(c, '?' | '#') || (c == ';' && engine == Engine::SqlServer);
    let Some((address, after)) = rest.split_once(is_start) else {
        return Ok((rest, Vec::new()));
    };
    let mut parameters = Vec::new();
    for parameter in after.split(['&', ';', '#']) {
        match parameter.split_once('=') {
            Some((name, value)) => {
                let value = decode(value).unwrap_or_else(|| value.to_owned());
                parameters.push((name.to_ascii_lowercase(), value));
            }
            // The address is still to come: what came before is part of a password.
            None if parameter.contains('@') => return Err(UrlError::InvalidPassword),
            None => {}
        }
    }
    Ok((address, parameters))
}

/// What the URI says besides its host. Parameters that DataForge has no field for are
/// passed over: most tune the program the URI was written for.
#[derive(Default)]
struct Parameters {
    user: String,
    password: Secret,
    database: String,
    ssl_mode: Option<SslMode>,
    encrypted: Option<bool>,
    any_certificate: bool,
    root_cert: Option<PathBuf>,
}

impl Parameters {
    fn read(&mut self, name: &str, value: String) -> Result<(), UrlError> {
        match name {
            "user" => self.user = value,
            "password" => self.password = Secret::new(value),
            "database" | "databasename" => self.database = value,
            "sslmode" | "ssl-mode" => self.ssl_mode = named_mode(&value)?,
            "ssl" | "tls" | "encrypt" | "usessl" => self.encrypted = Some(switch(&value)?),
            "tlsinsecure" | "tlsallowinvalidcertificates" | "trustservercertificate" => {
                self.any_certificate = switch(&value)?;
            }
            "sslrootcert" | "tlscafile" => self.root_cert = Some(value.into()),
            _ => {}
        }
        Ok(())
    }

    fn ssl_mode(&mut self, engine: Engine, host: &str) -> Option<SslMode> {
        let root_cert = self.root_cert.take();
        let mode = match (self.ssl_mode.take(), self.encrypted) {
            // As libpq does: a CA file is there to be checked against.
            (Some(SslMode::Require), _) if root_cert.is_some() => SslMode::VerifyCa { root_cert },
            (Some(SslMode::VerifyCa { .. }), _) => SslMode::VerifyCa { root_cert },
            (Some(SslMode::VerifyFull { .. }), _) => SslMode::VerifyFull { root_cert },
            (Some(mode), _) => mode,
            // MongoDB's `tls=true` checks the certificate.
            (None, Some(true)) if engine == Engine::MongoDb && !self.any_certificate => {
                SslMode::VerifyFull { root_cert }
            }
            (None, Some(false)) => SslMode::Disable,
            // Encryption without a check, whatever the default of the host.
            (None, _) if self.any_certificate => SslMode::Require,
            (None, encrypted) => match default_ssl_mode(engine, host) {
                // What the URI asks for makes the default no weaker.
                SslMode::VerifyFull { .. } if encrypted.is_some() || root_cert.is_some() => {
                    SslMode::VerifyFull { root_cert }
                }
                _ => return encrypted.map(|_| SslMode::Require),
            },
        };
        Some(mode)
    }
}

/// libpq's modes and MySQL's names of them; `None` for one that leaves the choice open.
fn named_mode(value: &str) -> Result<Option<SslMode>, UrlError> {
    let value = value.to_ascii_lowercase().replace('_', "-");
    let mode = match value.as_str() {
        "allow" => return Ok(None),
        // It would encrypt whenever it can: a server that cannot is refused, not trusted.
        "prefer" | "preferred" => "require",
        "disabled" => "disable",
        "required" => "require",
        "verify-identity" => "verify-full",
        name => name,
    };
    mode.parse().map(Some).map_err(|_| UrlError::InvalidTlsMode)
}

fn switch(value: &str) -> Result<bool, UrlError> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "mandatory" | "strict" => Ok(true),
        "false" | "0" | "no" | "optional" | "disable" => Ok(false),
        _ => Err(UrlError::InvalidTlsMode),
    }
}

#[cfg(test)]
mod tests;
