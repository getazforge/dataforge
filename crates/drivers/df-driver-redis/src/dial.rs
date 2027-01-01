//! How the server is reached, again too: stopping a command takes a second connection.

use std::io;
use std::sync::Arc;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, SslMode};
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, RedisConnectionInfo};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;

use crate::error;

/// Where the server is and how to log in to it. It holds the password: not `Debug`.
pub(crate) struct Dialer {
    /// The address to dial, which a tunnel makes other than the server's name.
    pub(crate) address: String,
    pub(crate) port: u16,
    pub(crate) login: RedisConnectionInfo,
    /// `None` talks in plain text.
    tls: Option<Tls>,
}

struct Tls {
    connector: TlsConnector,
    /// The server's own name, which its certificate is checked against.
    host: String,
    name: ServerName<'static>,
}

impl Dialer {
    pub(crate) fn new(
        config: &ConnectionConfig,
        login: RedisConnectionInfo,
    ) -> Result<Self, DriverError> {
        let tls = match config.ssl_mode {
            SslMode::Disable => None,
            _ => {
                let client = df_driver_tls::client_config(
                    &config.ssl_mode,
                    config.trusted_certificate.as_deref(),
                )?;
                let name = ServerName::try_from(config.host.clone())
                    .map_err(|err| failed(format!("invalid host name: {err}")))?;
                Some(Tls {
                    connector: TlsConnector::from(Arc::new(client)),
                    host: config.host.clone(),
                    name,
                })
            }
        };
        let address = config
            .host_addr
            .map_or_else(|| config.host.clone(), |address| address.to_string());
        Ok(Self {
            address,
            port: config.port,
            login,
            tls,
        })
    }

    /// A new connection, logged in. With TLS, nothing of the login is sent before the
    /// server's certificate has been checked. The caller bounds the time it takes.
    pub(crate) async fn connect(&self) -> Result<MultiplexedConnection, DriverError> {
        let socket = TcpStream::connect((self.address.as_str(), self.port))
            .await
            .map_err(|err| failed(err.to_string()))?;
        match &self.tls {
            None => self.log_in(socket).await,
            Some(tls) => {
                let stream = tls
                    .connector
                    .connect(tls.name.clone(), socket)
                    .await
                    .map_err(|err| refused(&err, &tls.host))?;
                self.log_in(stream).await
            }
        }
    }

    async fn log_in<S>(&self, stream: S) -> Result<MultiplexedConnection, DriverError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        // Commands run as long as they need, as a blocking one does; the user stops them.
        let config = AsyncConnectionConfig::new().set_response_timeout(None);
        let (connection, driver) =
            MultiplexedConnection::new_with_config(&self.login, stream, config)
                .await
                .map_err(|err| error::from_redis(&err))?;
        // It ends once every handle of the connection is dropped.
        tokio::spawn(driver);
        Ok(connection)
    }
}

/// A handshake that failed. What is not about the certificate means that the server did
/// not answer in TLS.
fn refused(err: &io::Error, host: &str) -> DriverError {
    df_driver_tls::from_handshake(err, host)
        .unwrap_or_else(|| failed(format!("the server does not support TLS: {err}")))
}

fn failed(message: String) -> DriverError {
    DriverError::new(ErrorKind::Connection, message)
}
