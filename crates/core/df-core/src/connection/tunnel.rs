//! Reaching a database through an SSH tunnel: the client, the driver or a dump tool,
//! connects to the tunnel's local port. A session keeps its tunnel open as long as it lasts.

use std::net::SocketAddr;

use df_driver_api::Session;
use forge_secrets::SecretStore;
use forge_ssh::{SshConfig, SshError, Tunnel};

use super::holding::HoldingSession;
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
        Ok(inner) => Ok(Box::new(HoldingSession::new(inner, tunnel))),
        Err(err) => Err(tunnel.take_failure().map_or(err, CoreError::from)),
    }
}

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
                trusted_certificate: None,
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
