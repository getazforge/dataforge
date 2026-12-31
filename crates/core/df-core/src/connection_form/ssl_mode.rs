use df_driver_api::{Engine, SslMode};

use crate::connection::is_remote;

/// The mode a new data source starts with (SEC-10): verified against the system's roots
/// for a PostgreSQL, Redis or SQL Server across a network, plain text for the rest.
pub(crate) fn default_ssl_mode(engine: Engine, host: &str) -> SslMode {
    let verifies = matches!(engine, Engine::Postgres | Engine::Redis | Engine::SqlServer);
    if verifies && is_remote(host) {
        SslMode::VerifyFull { root_cert: None }
    } else {
        SslMode::Disable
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
