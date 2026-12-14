use std::fmt;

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
}
