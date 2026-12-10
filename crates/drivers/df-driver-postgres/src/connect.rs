use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind};
use tokio_postgres::NoTls;

use crate::cancel::PgCanceller;
use crate::{PgSession, error};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens a session. TLS is not supported yet: it arrives with DG-CON-010 (rustls, P-02).
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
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
        .application_name("DataForge")
        .connect_timeout(CONNECT_TIMEOUT);
    if let Some(user) = &config.user {
        pg.user(user);
    }
    if let Some(password) = password {
        pg.password(password);
    }

    let (client, connection) = pg.connect(NoTls).await.map_err(error::from_pg)?;
    // The connection task ends when the client is dropped or the socket fails; a
    // failure surfaces as a closed-connection error on the next statement.
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let canceller = Arc::new(PgCanceller::new(client.cancel_token()));
    Ok(PgSession {
        client,
        canceller,
        sent: Vec::new(),
    })
}
