//! A session through an SSH tunnel: the driver connects to the tunnel's local port, and
//! the tunnel stays open as long as the session.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, RowStream, SchemaObjects, ServerInfo, Session,
    TableDetails,
};
use forge_secrets::SecretStore;
use forge_ssh::{SshConfig, Tunnel};

use super::{ConnectionProfile, open_session};
use crate::CoreError;

/// Opens `profile`'s session through `ssh`: its host and port are the database's as the
/// bastion sees them.
pub(super) async fn open_tunneled(
    ssh: &SshConfig,
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<Box<dyn Session>, CoreError> {
    let tunnel = Tunnel::open(ssh, &profile.config.host, profile.config.port).await?;
    let mut local = profile.clone();
    local.ssh = None;
    local.config.host = tunnel.local_addr().ip().to_string();
    local.config.port = tunnel.local_addr().port();
    // Boxed: `open_session` calls this function.
    match Box::pin(open_session(&local, secrets)).await {
        Ok(inner) => Ok(Box::new(TunneledSession {
            inner,
            _tunnel: tunnel,
        })),
        Err(err) => Err(tunnel.take_failure().map_or(err, CoreError::from)),
    }
}

#[derive(Debug)]
struct TunneledSession {
    // Declared first, so it is dropped before the tunnel that carries it.
    inner: Box<dyn Session>,
    _tunnel: Tunnel,
}

#[async_trait]
impl Session for TunneledSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<String>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.inner.execute_with_params(sql, params, max_rows).await
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        self.inner.scan(sql).await
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.inner.list_schemas().await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.inner.list_schema(schema).await
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        self.inner.describe_table(schema, table).await
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.inner.canceller()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.inner.closer()
    }

    fn take_sent(&mut self) -> Vec<String> {
        self.inner.take_sent()
    }

    fn take_notices(&mut self) -> Vec<String> {
        self.inner.take_notices()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        self.inner.server_info().await
    }
}
