use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind};
use mysql_async::{Conn, Opts, OptsBuilder};

use crate::link::Link;
use crate::{MySqlSession, error};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The server's own read-only mode for every transaction of the session.
const READ_ONLY: &str = "set session transaction read only";

/// Opens a session. TLS is not supported yet: it arrives with DG-CON-010 (rustls, P-02).
/// `LOCAL INFILE` stays off: no handler is installed, so the client never reads a file
/// on the server's request.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<MySqlSession, DriverError> {
    if config.engine != Engine::MySql {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            format!(
                "the MySQL driver cannot open a {} connection",
                config.engine
            ),
        ));
    }
    let control = options(config, password);
    let mut opts = OptsBuilder::from_opts(control.clone());
    let mut sent = Vec::new();
    if config.read_only {
        // `setup`, not `init`: it also runs again if the connection is ever reset.
        opts = opts.setup(vec![READ_ONLY]);
        sent.push(READ_ONLY.to_owned());
    }
    let conn = tokio::time::timeout(CONNECT_TIMEOUT, Conn::new(opts))
        .await
        .map_err(|_| DriverError::new(ErrorKind::Connection, "the connection timed out"))?
        .map_err(error::from_connect)?;
    let link = Arc::new(Link::new(control, conn.id()));
    Ok(MySqlSession {
        conn: Some(conn),
        link,
        sent,
    })
}

fn options(config: &ConnectionConfig, password: Option<&str>) -> Opts {
    OptsBuilder::default()
        .ip_or_hostname(config.host.clone())
        .tcp_port(config.port)
        .db_name(Some(config.database.clone()).filter(|name| !name.is_empty()))
        .user(config.user.clone())
        .pass(password)
        // Stay on the address the user gave instead of moving to the server's socket.
        .prefer_socket(false)
        // Affected rows count the rows matched, as PostgreSQL does, so an update that
        // leaves a value as it was still reports the row it hit.
        .client_found_rows(true)
        .into()
}
