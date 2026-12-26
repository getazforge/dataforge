//! The test server and the cleanup that the live SQL Server tests share.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]
// Each test binary uses its own part of this.
#![allow(dead_code)]

use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, RowSet, Session, SslMode};
use df_driver_mssql::{MssqlSession, connect};
use tokio::sync::{Mutex, MutexGuard};

pub fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

pub fn test_server() -> Option<(ConnectionConfig, String)> {
    let Ok(port) = std::env::var("DF_TEST_MSSQL_PORT") else {
        eprintln!("DF_TEST_MSSQL_PORT is not set; skipping");
        return None;
    };
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::SqlServer,
        host: var("DF_TEST_MSSQL_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_MSSQL_PORT is a port number"),
        database: var("DF_TEST_MSSQL_DB", "shop"),
        user: Some(var("DF_TEST_MSSQL_USER", "sa")),
        read_only: false,
        ssl_mode: SslMode::Disable,
    };
    Some((config, var("DF_TEST_MSSQL_PASSWORD", "")))
}

pub async fn session() -> Option<MssqlSession> {
    let (config, password) = test_server()?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

pub async fn run(session: &mut MssqlSession, sql: &str) -> ExecOutcome {
    session
        .execute(sql, 100)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"))
}

pub async fn rows(session: &mut MssqlSession, sql: &str) -> RowSet {
    match run(session, sql).await {
        ExecOutcome::Rows(set) => set,
        ExecOutcome::Command { .. } => panic!("`{sql}` returned no rows"),
    }
}

pub async fn one(session: &mut MssqlSession, sql: &str) -> Option<String> {
    rows(session, sql).await.rows.remove(0).remove(0)
}

/// One test of a binary at a time among those that change or read the catalog: creating,
/// altering and dropping objects locks catalog rows, which another test's catalog reads
/// need, and SQL Server ends one of the two as a deadlock victim. Declare the guard before
/// the test's `DropOnExit`, so that it is released after the objects are dropped.
pub async fn catalog_turn() -> MutexGuard<'static, ()> {
    static CATALOG: Mutex<()> = Mutex::const_new(());
    CATALOG.lock().await
}

/// Drops what a test created when it ends, also when an assertion fails. `objects`
/// reads as in `drop {object}`, such as `view df_it_1.v`, and is dropped in order.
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
