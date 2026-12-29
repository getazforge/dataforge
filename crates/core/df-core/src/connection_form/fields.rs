use df_driver_api::Engine;

/// The engines a connection URL can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlEngine {
    Postgres,
    MySql,
    MariaDb,
    MongoDb,
}

impl UrlEngine {
    pub fn engine(self) -> Engine {
        match self {
            Self::Postgres => Engine::Postgres,
            Self::MySql => Engine::MySql,
            Self::MariaDb => Engine::MariaDb,
            Self::MongoDb => Engine::MongoDb,
        }
    }

    /// `None` for an engine no connection URL names.
    pub(super) fn from_engine(engine: Engine) -> Option<Self> {
        match engine {
            Engine::Postgres => Some(Self::Postgres),
            Engine::MySql => Some(Self::MySql),
            Engine::MariaDb => Some(Self::MariaDb),
            Engine::MongoDb => Some(Self::MongoDb),
            Engine::Sqlite | Engine::SqlServer | Engine::Redis => None,
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::MySql | Self::MariaDb => 3306,
            Self::MongoDb => 27017,
        }
    }

    /// The scheme DataForge writes.
    pub(super) fn scheme(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::MariaDb => "mariadb",
            Self::MongoDb => "mongodb",
        }
    }

    /// The engine of a scheme, in any letter case.
    pub(super) fn from_scheme(scheme: &str) -> Option<Self> {
        match scheme.to_ascii_lowercase().as_str() {
            "postgres" | "postgresql" => Some(Self::Postgres),
            "mysql" => Some(Self::MySql),
            "mariadb" => Some(Self::MariaDb),
            "mongodb" => Some(Self::MongoDb),
            _ => None,
        }
    }
}

/// Where a data source connects. There is no password: a URL that carries one is
/// rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionFields {
    pub engine: Engine,
    pub host: String,
    pub port: u16,
    /// Empty when the URL names none.
    pub database: String,
    pub user: Option<String>,
    /// SQLite's database file, empty for a server. A `ConnectionConfig` carries it in
    /// `database`.
    pub path: String,
}
