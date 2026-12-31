//! Reaching a database through an SSH tunnel: the client, the driver or a dump tool,
//! connects to the tunnel's local port. A session keeps its tunnel open as long as it lasts.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, IndexDefinition, KeyValueStore, ReferencingKey,
    RowStream, SchemaDefaults, SchemaObjects, SequenceDefinition, ServerInfo, Session,
    TableDefinition, TableDetails, TypeDefinition, ViewDefinition,
};
use forge_secrets::SecretStore;
use forge_ssh::{SshConfig, SshError, Tunnel};

use super::{ConnectionProfile, open_session};
use crate::CoreError;

/// Opens a tunnel to `profile`'s server and returns it with the profile that connects
/// through it, which works for as long as the tunnel is kept.
pub(crate) async fn through(
    ssh: &SshConfig,
    profile: &ConnectionProfile,
) -> Result<(Tunnel, ConnectionProfile), SshError> {
    let tunnel = Tunnel::open(ssh, &profile.config.host, profile.config.port).await?;
    let local = at_local_end(profile, tunnel.local_addr());
    Ok((tunnel, local))
}

/// `profile` dialled at a tunnel's local end. Its host stays: it is the server's name.
fn at_local_end(profile: &ConnectionProfile, local_addr: SocketAddr) -> ConnectionProfile {
    let mut local = profile.clone();
    local.ssh = None;
    local.config.host_addr = Some(local_addr.ip());
    local.config.port = local_addr.port();
    local
}

/// Opens `profile`'s session through `ssh`: its host and port are the database's as the
/// bastion sees them.
pub(super) async fn open_tunneled(
    ssh: &SshConfig,
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<Box<dyn Session>, CoreError> {
    let (tunnel, local) = through(ssh, profile).await?;
    // Boxed: `open_session` calls this function.
    match Box::pin(open_session(&local, secrets)).await {
        Ok(inner) => Ok(Box::new(TunneledSession {
            inner,
            _tunnel: tunnel,
        })),
        Err(err) => Err(tunnel.take_failure().map_or(err, CoreError::from)),
    }
}

// `T` is what keeps the tunnel open; only the tests stand something else in for it.
#[derive(Debug)]
struct TunneledSession<T = Tunnel> {
    // Declared first, so it is dropped before the tunnel that carries it.
    inner: Box<dyn Session>,
    _tunnel: T,
}

// A method left to the trait's default never reaches the driver, which may override it:
// the lint makes Clippy reject one that is not forwarded here.
#[async_trait]
#[deny(clippy::missing_trait_methods)]
impl<T: fmt::Debug + Send> Session for TunneledSession<T> {
    async fn execute(&mut self, sql: &str, max_rows: usize) -> Result<ExecOutcome, DriverError> {
        self.inner.execute(sql, max_rows).await
    }

    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<df_driver_api::Param>],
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

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.inner.list_system_schemas().await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.inner.list_schema(schema).await
    }

    async fn schema_defaults(
        &mut self,
        schema: &str,
    ) -> Result<Option<SchemaDefaults>, DriverError> {
        self.inner.schema_defaults(schema).await
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        self.inner.describe_table(schema, table).await
    }

    async fn referencing_keys(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        self.inner.referencing_keys(schema, table).await
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        self.inner.table_definition(schema, table).await
    }

    async fn type_definitions(&mut self, schema: &str) -> Result<Vec<TypeDefinition>, DriverError> {
        self.inner.type_definitions(schema).await
    }

    async fn sequence_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        self.inner.sequence_definitions(schema).await
    }

    async fn describe_index(
        &mut self,
        schema: &str,
        index: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        self.inner.describe_index(schema, index).await
    }

    async fn describe_view(
        &mut self,
        schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        self.inner.describe_view(schema, view).await
    }

    async fn routine_source(&mut self, signature: &str) -> Result<String, DriverError> {
        self.inner.routine_source(signature).await
    }

    fn key_value(&mut self) -> Option<&mut dyn KeyValueStore> {
        self.inner.key_value()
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

#[cfg(test)]
mod forwarding;

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use df_driver_api::{ConnectionConfig, Engine, SslMode};
    use forge_secrets::SecretRef;

    use super::*;

    #[test]
    fn only_the_address_and_the_bastion_change_behind_a_tunnel() {
        let profile = ConnectionProfile {
            config: ConnectionConfig {
                name: "shop".to_owned(),
                engine: Engine::Postgres,
                host: "db.internal".to_owned(),
                host_addr: None,
                port: 5432,
                database: "shop".to_owned(),
                user: Some("audit".to_owned()),
                read_only: true,
                ssl_mode: SslMode::Require,
                properties: Vec::new(),
            },
            password: Some(SecretRef::new("shop")),
            application_name: Some("reports".to_owned()),
            ssh: Some(SshConfig {
                host: "bastion.example".to_owned(),
                port: 22,
                user: "tunnel".to_owned(),
                key_file: "id_ed25519".into(),
                known_hosts: "known_hosts".into(),
            }),
            ddl: None,
        };

        let local = at_local_end(&profile, (Ipv4Addr::LOCALHOST, 40123).into());

        let mut expected = profile.clone();
        expected.config.host_addr = Some(Ipv4Addr::LOCALHOST.into());
        expected.config.port = 40123;
        expected.ssh = None;
        assert_eq!(local, expected);
    }
}
