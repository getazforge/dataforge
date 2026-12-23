use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, SslMode};
use futures_util::{StreamExt, stream};
use tokio::sync::mpsc;
use tokio_postgres::AsyncMessage;
use tokio_postgres::config::SslMode as PgSslMode;

use crate::cancel::PgCanceller;
use crate::close::PgCloser;
use crate::{PgSession, error, tls};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How a session names itself to the server when the connection does not say.
const APPLICATION_NAME: &str = "DataForge";

/// Opens a session.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<PgSession, DriverError> {
    connect_as(config, password, None).await
}

/// [`connect`], naming the session `application_name` on the server.
pub async fn connect_as(
    config: &ConnectionConfig,
    password: Option<&str>,
    application_name: Option<&str>,
) -> Result<PgSession, DriverError> {
    if config.engine != Engine::Postgres {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            format!(
                "the PostgreSQL driver cannot open a {} connection",
                config.engine
            ),
        ));
    }
    let mut pg = tokio_postgres::Config::new();
    pg.host(&config.host)
        .port(config.port)
        .dbname(&config.database)
        .application_name(application_name.unwrap_or(APPLICATION_NAME))
        // Always set: the library's own default is `prefer`.
        .ssl_mode(match config.ssl_mode {
            SslMode::Disable => PgSslMode::Disable,
            // The library only knows whether to encrypt; the connector does the checking.
            SslMode::Require | SslMode::VerifyCa { .. } | SslMode::VerifyFull { .. } => {
                PgSslMode::Require
            }
        })
        .connect_timeout(CONNECT_TIMEOUT);
    if let Some(address) = config.host_addr {
        // `host` is then only the name TLS checks.
        pg.hostaddr(address);
    }
    if let Some(user) = &config.user {
        pg.user(user);
    }
    if let Some(password) = password {
        pg.password(password);
    }
    if config.read_only {
        // A startup option, so no statement is sent and `reset all` keeps it.
        pg.options("-c default_transaction_read_only=on");
    }

    let tls = tls::connector(&config.ssl_mode)?;
    let (client, mut connection) = pg.connect(tls.clone()).await.map_err(|err| {
        tls::from_handshake(&err, &config.host).unwrap_or_else(|| error::from_pg(err))
    })?;
    let (notice_tx, notices) = mpsc::unbounded_channel();
    // The connection task ends when the client is dropped, the socket fails or the
    // session is closed; a failure surfaces as a closed-connection error on the next statement. It reads the
    // socket in order, so a statement's notices are queued before its result arrives.
    let task = tokio::spawn(async move {
        let mut messages = stream::poll_fn(move |cx| connection.poll_message(cx));
        while let Some(Ok(message)) = messages.next().await {
            if let AsyncMessage::Notice(notice) = message {
                // The receiver is gone once the session is dropped; nothing to tell.
                let _ = notice_tx.send(notice.message().to_owned());
            }
        }
    });

    let canceller = Arc::new(PgCanceller::new(client.cancel_token(), tls));
    let closer = Arc::new(PgCloser::new(canceller.clone(), task.abort_handle()));
    Ok(PgSession {
        client,
        canceller,
        closer,
        sent: Vec::new(),
        notices,
    })
}
