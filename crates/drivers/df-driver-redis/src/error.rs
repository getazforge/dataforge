use df_driver_api::{DriverError, ErrorKind};
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, Client, RedisError, ServerError};

/// Commands run as long as they need, as a blocking one does; the user stops them.
/// Connecting is bounded by the caller.
pub(crate) async fn connected(client: &Client) -> Result<MultiplexedConnection, DriverError> {
    let config = AsyncConnectionConfig::new()
        .set_response_timeout(None)
        .set_connection_timeout(None);
    client
        .get_multiplexed_async_connection_with_config(&config)
        .await
        .map_err(|err| from_redis(&err))
}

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
