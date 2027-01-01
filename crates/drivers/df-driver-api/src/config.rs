use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;
use std::str::FromStr;

use crate::{DriverError, ErrorKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    SqlServer,
    MongoDb,
    Redis,
}

impl Engine {
    /// Whether the engine takes MySQL's protocol and SQL, which MariaDB shares.
    pub fn speaks_mysql(self) -> bool {
        matches!(self, Self::MySql | Self::MariaDb)
    }
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Sqlite => "SQLite",
            Self::SqlServer => "SQL Server",
            Self::MongoDb => "MongoDB",
            Self::Redis => "Redis",
        })
    }
}

/// Where and as whom to connect. Holds no secret: the password is resolved by the core
/// and handed to the driver only for the duration of `connect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionConfig {
    /// Display name, shown in prompts and logs.
    pub name: String,
    pub engine: Engine,
    /// The server's host name or address: the name its certificate has to carry, and
    /// what is dialled unless `host_addr` says otherwise.
    pub host: String,
    /// When set, drivers connect to this address and `host` is only the name the server
    /// is known by (the TLS name). It is where an open tunnel starts, so it is never saved.
    pub host_addr: Option<IpAddr>,
    pub port: u16,
    pub database: String,
    /// `None` connects without credentials.
    pub user: Option<String>,
    /// The session refuses to write: the driver sets the server's own read-only mode
    /// when the engine has one.
    pub read_only: bool,
    pub ssl_mode: SslMode,
    /// The server's certificate the user chose to trust, in PEM. With TLS it is then the
    /// only one accepted, whatever `ssl_mode` checks: its authority, its name and its dates
    /// do not count, and the server still has to prove that it holds its key. The drivers of
    /// PostgreSQL and Redis take it; the core refuses it for the others.
    pub trusted_certificate: Option<String>,
    /// Names and values of the driver's own settings, in the order given. The driver
    /// refuses to connect with one it does not know, see [`crate::property`].
    pub properties: Vec<(String, String)>,
}

/// Whether the connection is encrypted, with the names and meaning of libpq's `sslmode`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SslMode {
    /// Plain text.
    #[default]
    Disable,
    /// Encrypted, or no connection at all. The server's certificate is not verified.
    Require,
    /// Encrypted, to a server whose certificate is signed by a trusted authority (or is
    /// itself one of the trusted certificates). The name in it is not checked.
    VerifyCa {
        /// As in [`SslMode::VerifyFull`].
        root_cert: Option<PathBuf>,
    },
    /// [`SslMode::VerifyCa`], and the certificate names the host that was asked for.
    VerifyFull {
        /// PEM file of the only certificates to trust. `None` trusts the operating
        /// system's roots; a driver that cannot refuses to connect.
        root_cert: Option<PathBuf>,
    },
}

/// libpq's name of the mode, which [`SslMode::from_str`] reads back. It leaves out the
/// CA file.
impl fmt::Display for SslMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Disable => "disable",
            Self::Require => "require",
            Self::VerifyCa { .. } => "verify-ca",
            Self::VerifyFull { .. } => "verify-full",
        })
    }
}

impl FromStr for SslMode {
    type Err = DriverError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "disable" => Ok(Self::Disable),
            "require" => Ok(Self::Require),
            "verify-ca" => Ok(Self::VerifyCa { root_cert: None }),
            "verify-full" => Ok(Self::VerifyFull { root_cert: None }),
            other => Err(DriverError::new(
                ErrorKind::Unsupported,
                format!("SSL mode `{other}` is not supported"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mysql_and_mariadb_speak_mysql() {
        for (engine, speaks) in [
            (Engine::MySql, true),
            (Engine::MariaDb, true),
            (Engine::Postgres, false),
            (Engine::Sqlite, false),
            (Engine::SqlServer, false),
        ] {
            assert_eq!(engine.speaks_mysql(), speaks, "{engine}");
        }
    }

    #[test]
    fn parses_the_supported_ssl_modes() {
        assert_eq!("disable".parse(), Ok(SslMode::Disable));
        assert_eq!("require".parse(), Ok(SslMode::Require));
        assert_eq!(
            "verify-ca".parse(),
            Ok(SslMode::VerifyCa { root_cert: None })
        );
        assert_eq!(
            "verify-full".parse(),
            Ok(SslMode::VerifyFull { root_cert: None })
        );
        assert_eq!(SslMode::default(), SslMode::Disable);
    }

    #[test]
    fn displays_the_name_it_parses() {
        for name in ["disable", "require", "verify-ca", "verify-full"] {
            let shown = name.parse::<SslMode>().map(|mode| mode.to_string());
            assert_eq!(shown, Ok(name.to_owned()));
        }
    }

    #[test]
    fn refuses_any_other_ssl_mode() {
        for name in ["allow", "prefer", "Require", ""] {
            let err = name.parse::<SslMode>().unwrap_err();
            assert_eq!(err.kind, ErrorKind::Unsupported, "{name}");
        }
    }
}
