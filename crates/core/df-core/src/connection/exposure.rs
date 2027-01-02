//! How far a connection can be read, or answered by another server, on its way.

use std::net::IpAddr;

use df_driver_api::{Engine, SslMode};

use super::ConnectionProfile;

/// What a connection that crosses a network lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exposure {
    NotEncrypted,
    /// Encrypted, to whoever answers.
    CertificateNotChecked,
}

impl Exposure {
    /// `None` for a connection that is protected, stays on this machine or goes through a
    /// tunnel.
    pub fn of(profile: &ConnectionProfile) -> Option<Self> {
        let config = &profile.config;
        let connects = config.engine != Engine::Sqlite && profile.ddl.is_none();
        if !connects || profile.ssh.is_some() || !is_remote(&config.host) {
            return None;
        }
        match (config.engine, &config.ssl_mode) {
            // Their driver has no TLS.
            (Engine::MySql | Engine::MariaDb, _) | (_, SslMode::Disable) => {
                Some(Self::NotEncrypted)
            }
            (_, SslMode::Require) if config.trusted_certificate.is_some() => None,
            (_, SslMode::Require) => Some(Self::CertificateNotChecked),
            (_, SslMode::VerifyCa { .. } | SslMode::VerifyFull { .. }) => None,
        }
    }
}

/// Whether `host` names another machine: neither loopback nor the folder of a Unix socket.
pub(crate) fn is_remote(host: &str) -> bool {
    let local = host.is_empty()
        || host.starts_with('/')
        || host.eq_ignore_ascii_case("localhost")
        || host
            .parse()
            .is_ok_and(|address: IpAddr| address.is_loopback());
    !local
}

#[cfg(test)]
mod tests {
    use df_driver_api::ConnectionConfig;
    use forge_ssh::{SshAuth, SshConfig};

    use super::*;
    use crate::ddl_source::DdlSource;

    const NETWORKED: [Engine; 6] = [
        Engine::Postgres,
        Engine::MySql,
        Engine::MariaDb,
        Engine::SqlServer,
        Engine::MongoDb,
        Engine::Redis,
    ];

    fn profile(engine: Engine, host: &str, ssl_mode: SslMode) -> ConnectionProfile {
        ConnectionProfile {
            config: ConnectionConfig {
                name: "shop".to_owned(),
                engine,
                host: host.to_owned(),
                host_addr: None,
                port: 1,
                database: "shop".to_owned(),
                user: None,
                read_only: false,
                ssl_mode,
                properties: Vec::new(),
                trusted_certificate: None,
            },
            password: None,
            application_name: None,
            ssh: None,
            ddl: None,
        }
    }

    #[test]
    fn plain_text_is_exposed_only_across_a_network() {
        for engine in NETWORKED {
            for host in ["db.example.test", "10.0.0.1", "::2", "localhost.test"] {
                let exposure = Exposure::of(&profile(engine, host, SslMode::Disable));
                assert_eq!(exposure, Some(Exposure::NotEncrypted), "{engine} {host}");
            }
            for host in ["", "localhost", "LocalHost", "127.8.9.10", "::1", "/run/db"] {
                for mode in [SslMode::Disable, SslMode::Require] {
                    let exposure = Exposure::of(&profile(engine, host, mode));
                    assert_eq!(exposure, None, "{engine} {host}");
                }
            }
        }
    }

    #[test]
    fn a_mode_protects_as_far_as_it_checks_and_the_engine_has_it() {
        for (mode, exposure) in [
            (SslMode::Require, Some(Exposure::CertificateNotChecked)),
            (SslMode::VerifyCa { root_cert: None }, None),
            (SslMode::VerifyFull { root_cert: None }, None),
        ] {
            for engine in NETWORKED {
                let has_tls = !engine.speaks_mysql();
                let expected = if has_tls {
                    exposure
                } else {
                    Some(Exposure::NotEncrypted)
                };
                let found = Exposure::of(&profile(engine, "db", mode.clone()));
                assert_eq!(found, expected, "{engine} {mode}");
            }
        }
    }

    #[test]
    fn a_trusted_certificate_is_checked_wherever_there_is_tls() {
        for (mode, exposure) in [
            (SslMode::Require, None),
            (SslMode::Disable, Some(Exposure::NotEncrypted)),
        ] {
            let mut trusting = profile(Engine::Postgres, "db", mode);
            trusting.config.trusted_certificate = Some("PEM".to_owned());
            assert_eq!(Exposure::of(&trusting), exposure);
        }
    }

    #[test]
    fn a_tunnel_protects_every_engine() {
        for engine in NETWORKED {
            for mode in [SslMode::Disable, SslMode::Require] {
                let mut tunneled = profile(engine, "db", mode);
                tunneled.ssh = Some(
                    SshConfig {
                        host: "bastion.test".to_owned(),
                        port: 22,
                        user: "ops".to_owned(),
                        auth: SshAuth::KeyFile("id_ed25519".into()),
                        known_hosts: "known_hosts".into(),
                    }
                    .into(),
                );
                assert_eq!(Exposure::of(&tunneled), None, "{engine}");
            }
        }
    }

    #[test]
    fn files_are_not_connected_to() {
        let sqlite = profile(Engine::Sqlite, "db", SslMode::Disable);
        assert_eq!(Exposure::of(&sqlite), None);
        let mut ddl = profile(Engine::MySql, "db", SslMode::Disable);
        ddl.ddl = Some(DdlSource::default());
        assert_eq!(Exposure::of(&ddl), None);
    }
}
