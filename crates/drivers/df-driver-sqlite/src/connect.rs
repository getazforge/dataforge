use std::path::Path;
use std::sync::Arc;

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind};
use rusqlite::{Connection, OpenFlags};

use crate::link::Link;
use crate::{SqliteSession, error};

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
    let (path, read_only) = (config.database.clone(), config.read_only);
    let link = Link::open(move || open(Path::new(&path), read_only)).await?;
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
