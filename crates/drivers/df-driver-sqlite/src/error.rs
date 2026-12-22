use df_driver_api::{DriverError, ErrorKind};
use rusqlite::{Error, ErrorCode, ffi};

/// Keeps SQLite's extended result code, its message and, for a statement it cannot
/// parse, the position.
pub(crate) fn from_sqlite(err: Error) -> DriverError {
    match err {
        Error::SqliteFailure(failure, message) => {
            let message = message.unwrap_or_else(|| failure.to_string());
            failed(failure, message)
        }
        Error::SqlInputError {
            error,
            msg,
            sql,
            offset,
        } => DriverError {
            position: position(&sql, offset),
            ..failed(error, msg)
        },
        // Refused by `rusqlite` before anything ran, such as two statements in one text
        // or the wrong number of parameters: the connection is fine.
        other => DriverError::new(ErrorKind::Server, other.to_string()),
    }
}

/// [`from_sqlite`] while opening a file, where any failure means there is no connection.
pub(crate) fn from_open(err: Error) -> DriverError {
    DriverError {
        kind: ErrorKind::Connection,
        ..from_sqlite(err)
    }
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection is closed")
}

fn failed(failure: ffi::Error, message: String) -> DriverError {
    let kind = if failure.code == ErrorCode::OperationInterrupted {
        ErrorKind::Cancelled
    } else {
        ErrorKind::Server
    };
    DriverError {
        code: Some(failure.extended_code.to_string()),
        ..DriverError::new(kind, message)
    }
}

/// SQLite counts bytes from 0; the contract counts characters from 1.
fn position(sql: &str, offset: i32) -> Option<u32> {
    let before = sql.get(..usize::try_from(offset).ok()?)?;
    u32::try_from(before.chars().count() + 1).ok()
}
