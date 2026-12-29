use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, ErrorKind, Properties, Property, PropertyValues,
};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use crate::link::Link;
use crate::{SqliteSession, error};

const BUSY_TIMEOUT: &str = "busy_timeout";
const FOREIGN_KEYS: &str = "foreign_keys";

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[
    Property {
        name: BUSY_TIMEOUT,
        description: "Milliseconds to wait for a locked database",
        values: PropertyValues::Number(0..=3_600_000),
    },
    Property {
        name: FOREIGN_KEYS,
        description: "Enforce foreign keys",
        values: PropertyValues::Toggle,
    },
];

/// Opens the database file named by `config.database`; host, port and user do not
/// apply. The file must exist: a mistyped path is an error, not a new empty database.
pub async fn connect(config: &ConnectionConfig) -> Result<SqliteSession, DriverError> {
    if config.engine != Engine::Sqlite {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            format!(
                "the SQLite driver cannot open a {} connection",
                config.engine
            ),
        ));
    }
    let properties = Properties::check(PROPERTIES, &config.properties)?;
    let busy_timeout = properties.number(BUSY_TIMEOUT);
    let foreign_keys = properties.text(FOREIGN_KEYS).map(|value| value == "on");
    let (path, read_only) = (config.database.clone(), config.read_only);
    let link = Link::open(move || {
        let conn = open(Path::new(&path), read_only)?;
        if let Some(milliseconds) = busy_timeout {
            conn.busy_timeout(Duration::from_millis(milliseconds.into()))
                .map_err(error::from_open)?;
        }
        if let Some(enforced) = foreign_keys {
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, enforced)
                .map_err(error::from_open)?;
        }
        Ok(conn)
    })
    .await?;
    Ok(SqliteSession {
        link: Arc::new(link),
        sent: Vec::new(),
    })
}

fn open(path: &Path, read_only: bool) -> Result<Connection, DriverError> {
    // SQLite gives the empty name and `:memory:` a private database of their own.
    if !path.is_file() {
        return Err(DriverError::new(
            ErrorKind::Connection,
            format!("no database file at `{}`", path.display()),
        ));
    }
    // Neither `CREATE` nor `URI`: the path is a file name, taken literally.
    let access = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let conn = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(error::from_open)?;
    // SQLite reads nothing on open: ask now, so that a file that is not a database
    // fails here.
    conn.query_row("pragma schema_version", [], |_| Ok(()))
        .map_err(error::from_open)?;
    Ok(conn)
}
