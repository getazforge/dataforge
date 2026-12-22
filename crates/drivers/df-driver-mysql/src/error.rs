use df_driver_api::{DriverError, ErrorKind};
use mysql_async::{DriverError as ClientError, Error};

/// `ER_QUERY_INTERRUPTED`: the statement was stopped by `KILL QUERY`.
const QUERY_INTERRUPTED: u16 = 1317;

/// Keeps the server's error number as the code and its SQLSTATE in the detail.
pub(crate) fn from_mysql(err: Error) -> DriverError {
    match err {
        Error::Server(server) => DriverError {
            code: Some(server.code.to_string()),
            detail: Some(format!("SQLSTATE {}", server.state)),
            ..DriverError::new(
                if server.code == QUERY_INTERRUPTED {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Server
                },
                server.message,
            )
        },
        // Refused by the client before anything ran: the connection is fine. `mysql_async`
        // reads `:name` as a placeholder, so a statement written with one lands here.
        Error::Driver(
            e @ (ClientError::StmtParamsMismatch { .. }
            | ClientError::StmtParamsNumberExceedsLimit { .. }
            | ClientError::Params(_)
            | ClientError::MixedParams),
        ) => DriverError::new(ErrorKind::Server, e.to_string()),
        other => DriverError::new(ErrorKind::Connection, other.to_string()),
    }
}

/// [`from_mysql`] while opening a connection, where a refusal by the server (a wrong
/// password, an unknown database) means there is no connection.
pub(crate) fn from_connect(err: Error) -> DriverError {
    DriverError {
        kind: ErrorKind::Connection,
        ..from_mysql(err)
    }
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection is closed")
}

/// For a statement that was asked to stop and ended without the server saying so.
pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the statement was cancelled")
}

#[cfg(test)]
mod tests {
    use mysql_async::ServerError;

    use super::*;

    fn server(code: u16, state: &str) -> Error {
        Error::Server(ServerError {
            code,
            message: "message".to_owned(),
            state: state.to_owned(),
        })
    }

    #[test]
    fn keeps_the_servers_code_message_and_state() {
        let err = from_mysql(server(1146, "42S02"));
        assert_eq!(err.kind, ErrorKind::Server);
        assert_eq!(err.code.as_deref(), Some("1146"));
        assert_eq!(err.message, "message");
        assert_eq!(err.detail.as_deref(), Some("SQLSTATE 42S02"));
    }

    #[test]
    fn an_interrupted_statement_is_cancelled() {
        assert_eq!(from_mysql(server(1317, "70100")).kind, ErrorKind::Cancelled);
    }

    #[test]
    fn a_statement_the_client_refuses_keeps_the_connection() {
        let refused = Error::Driver(ClientError::StmtParamsMismatch {
            required: 1,
            supplied: 0,
        });
        assert_eq!(from_mysql(refused).kind, ErrorKind::Server);
    }

    #[test]
    fn a_refused_connection_keeps_the_code() {
        let err = from_connect(server(1045, "28000"));
        assert_eq!(err.kind, ErrorKind::Connection);
        assert_eq!(err.code.as_deref(), Some("1045"));
    }
}
