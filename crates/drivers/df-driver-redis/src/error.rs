use df_driver_api::{DriverError, ErrorKind};
use redis::{RedisError, ServerError};

pub(crate) fn from_redis(err: &RedisError) -> DriverError {
    match err.code() {
        Some(code) => server(code, err.detail()),
        // Not a reply: the connection failed, or what came was not the protocol.
        None => DriverError::new(ErrorKind::Connection, err.to_string()),
    }
}

pub(crate) fn from_server(err: &ServerError) -> DriverError {
    server(err.code(), err.details())
}

fn server(code: &str, message: Option<&str>) -> DriverError {
    DriverError {
        code: Some(code.to_owned()),
        ..DriverError::new(ErrorKind::Server, message.unwrap_or(code))
    }
}

pub(crate) fn unexpected(command: &str) -> DriverError {
    DriverError::new(
        ErrorKind::Server,
        format!("the server's reply to {command} was not understood"),
    )
}

pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the command was cancelled")
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the session is closed")
}

pub(crate) fn timed_out() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection timed out")
}
