use df_driver_api::{Engine, SslMode};

use crate::connection::is_remote;

/// The mode a new data source starts with (SEC-10): verified against the system's roots
/// for a PostgreSQL, Redis or SQL Server across a network, plain text for the rest.
pub(crate) fn default_ssl_mode(engine: Engine, host: &str) -> SslMode {
    if checks_certificates(engine) && is_remote(host) {
        SslMode::VerifyFull { root_cert: None }
    } else {
        SslMode::Disable
    }
}

/// Whether the engine's driver checks certificates, against the system's roots or a CA file
/// of the user's.
pub fn checks_certificates(engine: Engine) -> bool {
    matches!(engine, Engine::Postgres | Engine::Redis | Engine::SqlServer)
}

/// The modes the engine's driver connects with, none for an engine without a server.
pub fn ssl_modes(engine: Engine) -> &'static [SslMode] {
    const OFF: SslMode = SslMode::Disable;
    const VERIFY_CA: SslMode = SslMode::VerifyCa { root_cert: None };
    const VERIFY_FULL: SslMode = SslMode::VerifyFull { root_cert: None };
    const ALL: &[SslMode] = &[OFF, SslMode::Require, VERIFY_CA, VERIFY_FULL];
    const NO_CA_ALONE: &[SslMode] = &[OFF, SslMode::Require, VERIFY_FULL];
    const PLAIN: &[SslMode] = &[OFF];
    match engine {
        Engine::Postgres | Engine::Redis => ALL,
        // Their drivers cannot check the certificate without its name.
        Engine::SqlServer | Engine::MongoDb => NO_CA_ALONE,
        Engine::MySql | Engine::MariaDb => PLAIN,
        Engine::Sqlite => &[],
    }
}

/// Whether `mode` encrypts or checks less than `than`.
pub(crate) fn is_weaker(mode: &SslMode, than: &SslMode) -> bool {
    strength(mode) < strength(than)
}

fn strength(mode: &SslMode) -> u8 {
    match mode {
        SslMode::Disable => 0,
        SslMode::Require => 1,
        SslMode::VerifyCa { .. } => 2,
        SslMode::VerifyFull { .. } => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFYING: [Engine; 3] = [Engine::Postgres, Engine::Redis, Engine::SqlServer];

    #[test]
    fn only_a_remote_server_of_a_verifying_engine_is_verified() {
        for host in [
            "db.example.test",
            "10.0.0.1",
            "::2",
            "localhost.example.test",
        ] {
            for engine in VERIFYING {
                let mode = default_ssl_mode(engine, host);
                assert_eq!(mode, SslMode::VerifyFull { root_cert: None }, "{host}");
            }
            for engine in [Engine::MySql, Engine::MongoDb] {
                assert_eq!(default_ssl_mode(engine, host), SslMode::Disable, "{engine}");
            }
        }
        for host in [
            "",
            "localhost",
            "LocalHost",
            "127.0.0.1",
            "127.8.9.10",
            "::1",
            "/var/run/postgresql",
        ] {
            for engine in VERIFYING {
                let mode = default_ssl_mode(engine, host);
                assert_eq!(mode, SslMode::Disable, "{host}");
            }
        }
    }
}
