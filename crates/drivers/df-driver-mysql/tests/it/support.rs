//! The test server and the cleanup that live MySQL tests share. `df-core`'s grid tests
//! include this file too.

use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_mysql::{MySqlSession, connect};

pub fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

pub fn test_server(read_only: bool) -> Option<(ConnectionConfig, String)> {
    server_of(Engine::MySql, read_only)
}

/// The server the variables of `engine`, `DF_TEST_MYSQL_*` or `DF_TEST_MARIADB_*`, name.
/// `None`, and the test is skipped, when its port is not set.
pub fn server_of(engine: Engine, read_only: bool) -> Option<(ConnectionConfig, String)> {
    let prefix = match engine {
        Engine::MariaDb => "DF_TEST_MARIADB",
        _ => "DF_TEST_MYSQL",
    };
    let Ok(port) = std::env::var(format!("{prefix}_PORT")) else {
        eprintln!("{prefix}_PORT is not set; skipping");
        return None;
    };
    let var = |name: &str, default: &str| var(&format!("{prefix}_{name}"), default);
    let config = ConnectionConfig {
        name: "test".into(),
        engine,
        host: var("HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("a port number"),
        database: var("DB", "shop"),
        user: Some(var("USER", "audit")),
        read_only,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    Some((config, var("PASSWORD", "mysql")))
}

pub async fn connect_test(read_only: bool) -> Option<MySqlSession> {
    let (config, password) = test_server(read_only)?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

pub async fn session() -> Option<MySqlSession> {
    connect_test(false).await
}

pub async fn mariadb_session() -> Option<MySqlSession> {
    let (config, password) = server_of(Engine::MariaDb, false)?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

pub async fn run(session: &mut MySqlSession, sql: &str) -> ExecOutcome {
    session
        .execute(sql, 100)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"))
}

/// Drops what a test created when it ends, also when an assertion fails. `objects`
/// reads as in `drop {object}`, such as `view df_it_v`, and is dropped in order.
pub struct DropOnExit {
    engine: Engine,
    objects: Vec<String>,
}

impl DropOnExit {
    pub fn new(objects: impl IntoIterator<Item = String>) -> Self {
        Self::on(Engine::MySql, objects)
    }

    pub fn on(engine: Engine, objects: impl IntoIterator<Item = String>) -> Self {
        Self {
            engine,
            objects: objects.into_iter().collect(),
        }
    }
}

impl Drop for DropOnExit {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let objects = std::mem::take(&mut self.objects);
        let engine = self.engine;
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                let session = match engine {
                    Engine::MariaDb => mariadb_session().await,
                    _ => session().await,
                };
                let Some(mut s) = session else { return };
                for object in objects {
                    let (kind, name) = object.split_once(' ').expect("kind and name");
                    run(&mut s, &format!("drop {kind} if exists {name}")).await;
                }
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("the test's objects were not dropped");
        }
    }
}
