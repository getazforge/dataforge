//! The test server and the cleanup that live MySQL tests share. `df-core`'s grid tests
//! include this file too.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]
// Each test binary uses its own part of this.
#![allow(dead_code)]

use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_mysql::{MySqlSession, connect};

pub fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

pub fn test_server(read_only: bool) -> Option<(ConnectionConfig, String)> {
    let Ok(port) = std::env::var("DF_TEST_MYSQL_PORT") else {
        eprintln!("DF_TEST_MYSQL_PORT is not set; skipping");
        return None;
    };
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::MySql,
        host: var("DF_TEST_MYSQL_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_MYSQL_PORT is a port number"),
        database: var("DF_TEST_MYSQL_DB", "shop"),
        user: Some(var("DF_TEST_MYSQL_USER", "audit")),
        read_only,
        ssl_mode: SslMode::Disable,
    };
    Some((config, var("DF_TEST_MYSQL_PASSWORD", "mysql")))
}

pub async fn connect_test(read_only: bool) -> Option<MySqlSession> {
    let (config, password) = test_server(read_only)?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

pub async fn session() -> Option<MySqlSession> {
    connect_test(false).await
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
    objects: Vec<String>,
}

impl DropOnExit {
    pub fn new(objects: impl IntoIterator<Item = String>) -> Self {
        Self {
            objects: objects.into_iter().collect(),
        }
    }
}

impl Drop for DropOnExit {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let objects = std::mem::take(&mut self.objects);
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                let Some(mut s) = session().await else { return };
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
