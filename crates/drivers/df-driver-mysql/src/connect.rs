use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, SslMode};
use mysql_async::{Conn, Opts, OptsBuilder};

use crate::flavor::Flavor;
use crate::link::Link;
use crate::{MySqlSession, error};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The server's own read-only mode for every transaction of the session.
const READ_ONLY: &str = "set session transaction read only";

/// Opens a session. TLS is not supported yet: it arrives with DG-CON-010 (rustls, P-02),
/// and until then a configuration that asks for it is refused rather than sent in plain text.
/// `LOCAL INFILE` stays off: no handler is installed, so the client never reads a file
/// on the server's request.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<MySqlSession, DriverError> {
    if !config.engine.speaks_mysql() {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            format!(
                "the MySQL driver cannot open a {} connection",
                config.engine
            ),
        ));
    }
    if config.ssl_mode != SslMode::Disable {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            "the MySQL driver does not support TLS yet",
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
    let open = async {
        let mut conn = Conn::new(opts).await?;
        let flavor = Flavor::of(&mut conn).await?;
        Ok((conn, flavor))
    };
    let (conn, flavor) = tokio::time::timeout(CONNECT_TIMEOUT, open)
        .await
        .map_err(|_| DriverError::new(ErrorKind::Connection, "the connection timed out"))?
        .map_err(error::from_connect)?;
    let link = Arc::new(Link::new(control, conn.id()));
    Ok(MySqlSession {
        conn: Some(conn),
        link,
        flavor,
        sent,
        notices: Vec::new(),
    })
}

fn options(config: &ConnectionConfig, password: Option<&str>) -> Opts {
    let address = config
        .host_addr
        .map_or_else(|| config.host.clone(), |address| address.to_string());
    OptsBuilder::default()
        .ip_or_hostname(address)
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

#[cfg(test)]
mod tests {
    use std::io;
    use std::net::{Ipv4Addr, TcpListener};

    use df_driver_api::Engine;

    use super::*;

    #[test]
    fn a_host_address_is_dialled_instead_of_the_host() {
        let mut config = ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::MySql,
            host: "db.internal".to_owned(),
            host_addr: None,
            port: 3306,
            database: "shop".to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
        };
        assert_eq!(options(&config, None).ip_or_hostname(), "db.internal");

        config.host_addr = Some(Ipv4Addr::LOCALHOST.into());

        assert_eq!(options(&config, None).ip_or_hostname(), "127.0.0.1");
    }

    #[tokio::test]
    async fn refuses_tls_before_opening_a_socket() -> io::Result<()> {
        // A listener that is never served: a connection attempt would wait in its queue.
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        for ssl_mode in [
            SslMode::Require,
            SslMode::VerifyCa { root_cert: None },
            SslMode::VerifyFull { root_cert: None },
        ] {
            let config = ConnectionConfig {
                name: "test".to_owned(),
                engine: Engine::MySql,
                host: "127.0.0.1".to_owned(),
                host_addr: None,
                port: listener.local_addr()?.port(),
                database: "shop".to_owned(),
                user: None,
                read_only: false,
                ssl_mode,
            };

            let kind = connect(&config, None).await.err().map(|err| err.kind);

            assert_eq!(kind, Some(ErrorKind::Unsupported));
            let accepted = listener.accept().map_err(|err| err.kind());
            assert!(matches!(accepted, Err(io::ErrorKind::WouldBlock)));
        }
        Ok(())
    }
}
