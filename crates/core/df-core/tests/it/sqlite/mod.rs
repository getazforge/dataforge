//! SQLite, on files of their own.

mod completion;
pub(crate) mod grid;
mod schema;
mod table_actions;

use std::fs;
use std::path::PathBuf;

use df_core::export::{ExportOptions, to_writer};
use df_core::{ConfirmAnswer, Format, ObjectAction, QueryTab, ScriptConfirmation, TxEnd, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, Session, SslMode};
use df_driver_sqlite::{SqliteSession, connect};

/// A new database file in the build directory, with a query tab on it and a second
/// session that plays the oracle.
struct Database {
    dir: PathBuf,
    config: ConnectionConfig,
    tab: QueryTab,
    oracle: SqliteSession,
}

impl Database {
    async fn create(name: &str, setup: &[&str]) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("test.db");
        fs::write(&file, []).unwrap();
        let config = ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Sqlite,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: file.to_str().unwrap().to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        };
        let mut oracle = connect(&config).await.unwrap();
        for statement in setup {
            oracle.execute(statement, 100).await.unwrap();
        }
        let session = Box::new(connect(&config).await.unwrap());
        let tab = QueryTab::new(session, &config, TxMode::Auto);
        Self {
            dir,
            config,
            tab,
            oracle,
        }
    }

    /// Confirms the script and expects all of it to be committed.
    async fn run(&mut self, confirmation: ScriptConfirmation) {
        let run = confirmation
            .answer(ConfirmAnswer::Run, &mut self.tab)
            .await
            .unwrap();
        assert!(run.first_error().is_none(), "{:?}", run.first_error());
        assert!(matches!(run.transaction, Some(TxEnd::Committed)));
    }

    /// Confirms the action and expects the server to accept it.
    async fn act(&mut self, action: ObjectAction) {
        let confirmation = action.preview(Engine::Sqlite).unwrap();
        let result = confirmation
            .answer(ConfirmAnswer::Run, &mut self.tab)
            .await
            .unwrap();
        assert!(result.outcome.is_ok(), "{:?}", result.outcome);
    }

    async fn rows(&mut self, sql: &str) -> Vec<Row> {
        match self.oracle.execute(sql, 100).await.unwrap() {
            ExecOutcome::Rows(set) => set.rows,
            ExecOutcome::Command { .. } => Vec::new(),
        }
    }

    fn remove(self) {
        drop((self.tab, self.oracle));
        // Leftovers are in the build directory.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn json_writes_the_numbers_of_expressions_as_numbers() {
    let mut db = Database::create("json", &[]).await;
    let mut json = Vec::new();
    let options = ExportOptions {
        format: Format::Json,
        header: true,
    };
    db.tab
        .stream_read("select count(*), 1.5, 'x'", async |rows| {
            to_writer(rows, &mut json, options).await
        })
        .await
        .unwrap();
    assert_eq!(
        String::from_utf8(json).unwrap(),
        "[\n  {\n    \"count(*)\": 1,\n    \"1.5\": 1.5,\n    \"'x'\": \"x\"\n  }\n]\n"
    );
    db.remove();
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}
