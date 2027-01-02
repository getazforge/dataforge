use std::error::Error as _;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, ErrorKind, Properties, Property, PropertyValues, SslMode,
};
use futures_util::{StreamExt, stream};
use tokio::sync::mpsc;
use tokio_postgres::AsyncMessage;
use tokio_postgres::config::SslMode as PgSslMode;
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::cancel::PgCanceller;
use crate::close::PgCloser;
use crate::{PgSession, error};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How a session names itself to the server when the connection does not say.
const APPLICATION_NAME: &str = "DataForge";

const KEEPALIVES_IDLE: &str = "keepalives_idle";

/// The properties the client acts on, under the names libpq gives them too. The others are
/// settings of the server.
pub const CLIENT_PROPERTIES: [&str; 2] = [Property::CONNECT_TIMEOUT.name, KEEPALIVES_IDLE];

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[
    Property::CONNECT_TIMEOUT,
    Property {
        name: KEEPALIVES_IDLE,
        description: "Idle seconds before a TCP keepalive is sent",
        values: PropertyValues::Number(1..=86_400),
    },
    Property {
        name: "statement_timeout",
        description: "Milliseconds a statement may run; 0 for no limit",
        values: PropertyValues::Number(MILLISECONDS),
    },
    Property {
        name: "lock_timeout",
        description: "Milliseconds a statement waits for a lock; 0 for no limit",
        values: PropertyValues::Number(MILLISECONDS),
    },
    Property {
        name: "idle_in_transaction_session_timeout",
        description: "Idle milliseconds before an open transaction ends the session; 0 for no limit",
        values: PropertyValues::Number(MILLISECONDS),
    },
    Property {
        name: "search_path",
        description: "Schemas looked in for a name without one",
        values: PropertyValues::Text,
    },
    Property {
        name: "timezone",
        description: "Time zone of the session",
        values: PropertyValues::Text,
    },
];

/// The server keeps its timeouts in a signed integer.
const MILLISECONDS: RangeInclusive<u32> = 0..=i32::MAX as u32;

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
    let properties = Properties::check(PROPERTIES, &config.properties)?;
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
        .connect_timeout(properties.connect_timeout(CONNECT_TIMEOUT));
    if let Some(seconds) = properties.number(KEEPALIVES_IDLE) {
        pg.keepalives_idle(Duration::from_secs(seconds.into()));
    }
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
    let mut options = startup_options(&config.properties);
    if config.read_only {
        options.push_str(" -c default_transaction_read_only=on");
    }
    pg.options(options);

    let trusted = config.trusted_certificate.as_deref();
    let tls = MakeRustlsConnect::new(df_driver_tls::client_config(&config.ssl_mode, trusted)?);
    let (client, mut connection) = pg.connect(tls.clone()).await.map_err(|err| {
        // The TLS library's error arrives inside an I/O error, the client's source.
        err.source()
            .and_then(|source| source.downcast_ref())
            .and_then(|source| df_driver_tls::from_handshake(source, &config.host))
            .unwrap_or_else(|| error::from_pg(err))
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

/// The settings the server starts the session with, as its command line takes them: no
/// statement is sent, and `reset all` keeps them.
pub fn startup_options(properties: &[(String, String)]) -> String {
    let settings = properties
        .iter()
        .filter(|(name, _)| !CLIENT_PROPERTIES.contains(&name.as_str()));
    let options: Vec<String> = settings
        .map(|(name, value)| {
            let mut option = format!("-c {name}=");
            for c in value.chars() {
                // A bare space would start another option.
                if c.is_whitespace() || c == '\\' {
                    option.push('\\');
                }
                option.push(c);
            }
            option
        })
        .collect();
    options.join(" ")
}
