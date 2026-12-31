use df_driver_api::{Engine, SslMode};

use crate::connection::is_remote;

/// The mode a new data source starts with (SEC-10): verified against the system's roots
/// for a PostgreSQL or Redis server across a network, plain text for the rest.
pub(crate) fn default_ssl_mode(engine: Engine, host: &str) -> SslMode {
    if matches!(engine, Engine::Postgres | Engine::Redis) && is_remote(host) {
        SslMode::VerifyFull { root_cert: None }
    } else {
        SslMode::Disable
    }
}

/// The modes the engine's driver connects with, none for an engine without a server.
pub fn ssl_modes(engine: Engine) -> &'static [SslMode] {
    const OFF: SslMode = SslMode::Disable;
    const VERIFY_CA: SslMode = SslMode::VerifyCa { root_cert: None };
    const VERIFY_FULL: SslMode = SslMode::VerifyFull { root_cert: None };
    const ALL: &[SslMode] = &[OFF, SslMode::Require, VERIFY_CA, VERIFY_FULL];
    const NO_CA_ALONE: &[SslMode] = &[OFF, SslMode::Require, VERIFY_FULL];
    const UNCHECKED: &[SslMode] = &[OFF, SslMode::Require];
    const PLAIN: &[SslMode] = &[OFF];
    match engine {
        Engine::Postgres | Engine::Redis => ALL,
        Engine::MongoDb => NO_CA_ALONE,
        Engine::SqlServer => UNCHECKED,
        Engine::MySql | Engine::MariaDb => PLAIN,
        Engine::Sqlite => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_remote_postgresql_or_redis_is_verified() {
        for host in [
            "db.example.test",
            "10.0.0.1",
            "::2",
            "localhost.example.test",
        ] {
            for engine in [Engine::Postgres, Engine::Redis] {
                let mode = default_ssl_mode(engine, host);
                assert_eq!(mode, SslMode::VerifyFull { root_cert: None }, "{host}");
            }
            for engine in [Engine::MySql, Engine::MongoDb, Engine::SqlServer] {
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
            for engine in [Engine::Postgres, Engine::Redis] {
                let mode = default_ssl_mode(engine, host);
                assert_eq!(mode, SslMode::Disable, "{host}");
            }
        }
    }
}
