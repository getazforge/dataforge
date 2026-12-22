use std::fmt;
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
    pub host: String,
    pub port: u16,
    pub database: String,
    /// `None` connects without credentials.
    pub user: Option<String>,
    /// The session refuses to write: the driver sets the server's own read-only mode
    /// when the engine has one.
    pub read_only: bool,
    pub ssl_mode: SslMode,
}

/// Whether the connection is encrypted, with the names and meaning of libpq's `sslmode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SslMode {
    /// Plain text.
    #[default]
    Disable,
    /// Encrypted, or no connection at all. The server's certificate is not verified.
    Require,
}

impl FromStr for SslMode {
    type Err = DriverError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "disable" => Ok(Self::Disable),
            "require" => Ok(Self::Require),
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
    fn parses_the_supported_ssl_modes() {
        assert_eq!("disable".parse(), Ok(SslMode::Disable));
        assert_eq!("require".parse(), Ok(SslMode::Require));
        assert_eq!(SslMode::default(), SslMode::Disable);
    }

    #[test]
    fn refuses_any_other_ssl_mode() {
        for name in ["prefer", "verify-full", "Require", ""] {
            let err = name.parse::<SslMode>().unwrap_err();
            assert_eq!(err.kind, ErrorKind::Unsupported, "{name}");
        }
    }
}
