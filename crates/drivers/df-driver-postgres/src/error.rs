use std::error::Error as _;

use df_driver_api::{DriverError, ErrorKind};
use tokio_postgres::error::{ErrorPosition, SqlState};

/// Keeps the server's SQLSTATE, detail, hint and position when there are any.
pub(crate) fn from_pg(err: tokio_postgres::Error) -> DriverError {
    let Some(db) = err.as_db_error() else {
        // No server diagnostic: an I/O or protocol failure. User values are decoded
        // leniently (see `decode`); a decoding error in a catalog query is a driver bug
        // and is reported the same way rather than hidden.
        return DriverError::new(ErrorKind::Connection, describe(&err));
    };
    let kind = if *db.code() == SqlState::QUERY_CANCELED {
        ErrorKind::Cancelled
    } else {
        ErrorKind::Server
    };
    DriverError {
        kind,
        message: db.message().to_owned(),
        code: Some(db.code().code().to_owned()),
        detail: db.detail().map(str::to_owned),
        hint: db.hint().map(str::to_owned),
        position: match db.position() {
            Some(ErrorPosition::Original(position)) => Some(*position),
            _ => None,
        },
        refused_certificate: None,
    }
}

/// `tokio-postgres` puts the useful part ("connection refused", "password
/// authentication failed") in the error's source chain.
fn describe(err: &tokio_postgres::Error) -> String {
    let mut message = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}
