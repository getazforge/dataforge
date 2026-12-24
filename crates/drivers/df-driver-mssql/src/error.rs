use df_driver_api::{DriverError, ErrorKind};
use tiberius::error::Error;

/// From this severity on, the server ends the connection.
const FATAL_SEVERITY: u8 = 20;

/// Keeps the server's error number as the code.
pub(crate) fn from_tiberius(err: Error) -> DriverError {
    match err {
        Error::Server(server) => DriverError {
            code: Some(server.code().to_string()),
            detail: Some(format!(
                "severity {}, state {}, line {}",
                server.class(),
                server.state(),
                server.line()
            )),
            ..DriverError::new(
                if server.class() >= FATAL_SEVERITY {
                    ErrorKind::Connection
                } else {
                    ErrorKind::Server
                },
                server.message(),
            )
        },
        // A value the client could not read or send.
        e @ (Error::Conversion(_) | Error::Encoding(_) | Error::Utf8 | Error::Utf16) => {
            DriverError::new(ErrorKind::Server, e.to_string())
        }
        other => DriverError::new(ErrorKind::Connection, other.to_string()),
    }
}

/// [`from_tiberius`] while opening a connection, where a refusal by the server (a failed
/// login, an unknown database) means there is no connection.
pub(crate) fn from_connect(err: Error) -> DriverError {
    DriverError {
        kind: ErrorKind::Connection,
        ..from_tiberius(err)
    }
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection is closed")
}

pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the statement was cancelled")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_exchange_is_a_connection_error() {
        let err = from_tiberius(Error::Protocol("invalid token type 0".into()));
        assert_eq!(err.kind, ErrorKind::Connection);
    }
}
