use std::net::IpAddr;

use df_driver_api::{Engine, SslMode};

/// The mode a new data source starts with (SEC-10): verified against the system's roots
/// for a PostgreSQL server across a network, plain text for the rest.
pub(crate) fn default_ssl_mode(engine: Engine, host: &str) -> SslMode {
    if engine == Engine::Postgres && is_remote(host) {
        SslMode::VerifyFull { root_cert: None }
    } else {
        SslMode::Disable
    }
}

/// Whether `host` names another machine: neither loopback nor the folder of a Unix socket.
fn is_remote(host: &str) -> bool {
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
    use super::*;

    #[test]
    fn only_a_remote_postgresql_is_verified() {
        for host in [
            "db.example.test",
            "10.0.0.1",
            "::2",
            "localhost.example.test",
        ] {
            let mode = default_ssl_mode(Engine::Postgres, host);
            assert_eq!(mode, SslMode::VerifyFull { root_cert: None }, "{host}");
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
            let mode = default_ssl_mode(Engine::Postgres, host);
            assert_eq!(mode, SslMode::Disable, "{host}");
        }
    }
}
