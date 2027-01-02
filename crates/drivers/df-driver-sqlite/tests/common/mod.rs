//! A database file of its own per test, under Cargo's scratch directory.

use std::fs;
use std::path::PathBuf;

use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_sqlite::{SqliteSession, connect};

pub struct TestDb {
    pub dir: PathBuf,
}

impl TestDb {
    /// `name` must be unique among the tests; an empty file is an empty database.
    pub fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("sqlite-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("test.db"), []).unwrap();
        Self { dir }
    }

    pub fn config(&self) -> ConnectionConfig {
        ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Sqlite,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: self.dir.join("test.db").to_str().unwrap().to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        }
    }

    pub async fn connect(&self) -> SqliteSession {
        connect(&self.config()).await.unwrap()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // The connection's thread may still hold the file (Windows); leftovers are in
        // the build directory.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub async fn run(session: &mut SqliteSession, sql: &str) -> u64 {
    match session.execute(sql, 100).await.unwrap() {
        ExecOutcome::Command { rows_affected } => rows_affected,
        ExecOutcome::Rows(set) => panic!("unexpected rows: {set:?}"),
    }
}
