//! A commit refused by a real server, through a query tab and a table grid. The SQLite
//! tests use a file of their own. The PostgreSQL ones run when `DF_TEST_PG_PORT` is set;
//! see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use std::fs;
use std::path::PathBuf;

use df_core::{CoreError, ParamValues, QueryTab, TableGrid, TxMode, TxState};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};

use crate::guard::DropGuard;

pub(crate) fn sqlite_config(name: &str) -> ConnectionConfig {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("failed-commit-{name}-{}.db", std::process::id()));
    fs::write(&file, []).unwrap();
    ConnectionConfig {
        name: "test".into(),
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
    }
}

/// A session that checks foreign keys, which SQLite leaves off.
pub(crate) async fn sqlite(config: &ConnectionConfig) -> Box<dyn Session> {
    let mut session = df_driver_sqlite::connect(config).await.unwrap();
    session
        .execute("pragma foreign_keys = on", 0)
        .await
        .unwrap();
    Box::new(session)
}

pub(crate) fn pg_config() -> Option<(ConnectionConfig, String)> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    Some((config, var("DF_TEST_PG_PASSWORD", "postgres")))
}

pub(crate) async fn pg(config: &ConnectionConfig, password: &str) -> Box<dyn Session> {
    let session = df_driver_postgres::connect(config, Some(password)).await;
    Box::new(session.expect("connects"))
}

async fn run(tab: &mut QueryTab, sql: &str) -> Result<ExecOutcome, CoreError> {
    tab.run_statement(sql, &ParamValues::new()).await.outcome
}

/// The first value of a one-row query.
pub(crate) async fn value(session: &mut dyn Session, sql: &str) -> String {
    match session.execute(sql, 1).await.unwrap() {
        ExecOutcome::Rows(set) => set.rows[0][0].clone().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// `p (id)`, and `c (p)` referencing it, checked at commit.
async fn create(session: &mut dyn Session, parent: &str, child: &str) {
    for sql in [
        format!("create table {parent} (id int primary key)"),
        format!(
            "create table {child} (id int primary key, \
             p int references {parent} deferrable initially deferred)"
        ),
    ] {
        session.execute(&sql, 0).await.unwrap();
    }
}

#[tokio::test]
async fn sqlite_keeps_the_transaction_for_the_data_to_be_fixed() {
    let config = sqlite_config("tab");
    let mut other = sqlite(&config).await;
    create(other.as_mut(), "p", "c").await;
    let mut tab = QueryTab::new(sqlite(&config).await, &config, TxMode::Manual);
    run(&mut tab, "insert into c values (1, 7)").await.unwrap();

    assert!(tab.commit().await.is_err());
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    assert!(run(&mut tab, "commit").await.is_err());
    assert_eq!(tab.tx_state(), TxState::InTransaction);

    run(&mut tab, "insert into p values (7)").await.unwrap();
    tab.commit().await.unwrap();
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert_eq!(value(other.as_mut(), "select count(*) from c").await, "1");
}

#[tokio::test]
async fn a_sqlite_grid_stays_usable_after_a_refused_commit() {
    let config = sqlite_config("grid");
    let mut other = sqlite(&config).await;
    create(other.as_mut(), "p", "c").await;
    other.execute("insert into p values (1)", 0).await.unwrap();
    other
        .execute("insert into c values (1, 1)", 0)
        .await
        .unwrap();
    let mut grid = TableGrid::open(sqlite(&config).await, Engine::Sqlite, "main", "c", 10)
        .await
        .unwrap();

    // Auto commit: nothing is kept, and the next submit can begin.
    grid.edit_cell(0, "p", Some("7".into())).unwrap();
    assert!(grid.submit().await.is_err());
    assert_eq!(grid.pending().len(), 1);
    assert!(grid.submit().await.is_err());
    assert_eq!(value(other.as_mut(), "select p from c").await, "1");

    // Manual: the submitted change waits in the transaction the commit left open.
    grid.set_tx_mode(TxMode::Manual);
    grid.submit().await.unwrap();
    assert!(grid.commit().await.is_err());
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    grid.rollback().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::Idle);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_postgres_refuses_a_commit_manual_mode_begins_again() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let schema = format!("df_it_failed_commit_{}", std::process::id());
    let (p, c) = (format!("{schema}.p"), format!("{schema}.c"));
    let _guard = DropGuard::schema(&schema);
    let mut other = pg(&config, &password).await;
    for sql in [
        format!("drop schema if exists {schema} cascade"),
        format!("create schema {schema}"),
    ] {
        other.execute(&sql, 0).await.unwrap();
    }
    create(other.as_mut(), &p, &c).await;
    let count = format!("select count(*) from {p}");
    let mut tab = QueryTab::new(pg(&config, &password).await, &config, TxMode::Manual);
    let orphan = format!("insert into {c} values (1, 7)");

    // Through the button, then typed in its forms.
    let commits = [None, Some("commit"), Some("end"), Some("commit and chain")];
    for (id, commit) in commits.into_iter().enumerate() {
        run(&mut tab, &orphan).await.unwrap();
        match commit {
            None => assert!(tab.commit().await.is_err()),
            Some(sql) => assert!(run(&mut tab, sql).await.is_err()),
        }
        assert_eq!(tab.tx_state(), TxState::Idle, "{commit:?}");

        run(&mut tab, &format!("insert into {p} values ({id})"))
            .await
            .unwrap();
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{commit:?}");
        assert_eq!(value(other.as_mut(), &count).await, id.to_string());
        tab.commit().await.unwrap();
        assert_eq!(value(other.as_mut(), &count).await, (id + 1).to_string());
    }

    // A commit the server cannot parse ends nothing.
    run(&mut tab, &orphan).await.unwrap();
    assert!(run(&mut tab, "commit garbage").await.is_err());
    assert_eq!(tab.tx_state(), TxState::Failed);
    assert!(matches!(
        tab.commit().await,
        Err(CoreError::TransactionFailed)
    ));
    tab.rollback().await.unwrap();

    // The grid's commit, under the same rule.
    let session = pg(&config, &password).await;
    let mut grid = TableGrid::open(session, Engine::Postgres, &schema, "c", 10)
        .await
        .unwrap();
    grid.set_tx_mode(TxMode::Manual);
    grid.insert_row(vec![
        ("id".into(), Some("1".into())),
        ("p".into(), Some("7777".into())),
    ])
    .unwrap();
    grid.submit().await.unwrap();
    assert!(grid.commit().await.is_err());
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert!(grid.window().rows.is_empty());
}
