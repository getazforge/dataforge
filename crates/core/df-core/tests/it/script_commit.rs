//! A script in one transaction that ends with its own `commit` or `rollback`, or fails
//! after a `commit and chain`, on a real server. The SQLite test uses a file of its own; a server's runs when its
//! `DF_TEST_*_PORT` is set.

use df_core::{ParamValues, QueryTab, ScriptMode, TxEnd, TxMode, TxState};
use df_driver_api::{ConnectionConfig, ExecOutcome, Session};

use crate::failed_commit::{pg, pg_config, sqlite, sqlite_config};
use crate::guard::DropGuard;
use crate::mysql::{support as mysql, table::table, turn::shared_turn};

/// Runs a script that opens with `opening` and ends with its own `commit`, and asks
/// `other` for what it stored.
async fn commits(
    session: Box<dyn Session>,
    config: &ConnectionConfig,
    other: &mut dyn Session,
    table: &str,
    opening: &str,
) {
    let engine = config.engine;
    let mut tab = QueryTab::new(session, config, TxMode::Auto);
    let script = format!("{opening} insert into {table} values (1); commit;");

    let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;

    assert!(
        matches!(run.transaction, Some(TxEnd::CommittedByScript)),
        "{engine}: {run:?}"
    );
    assert!(run.first_error().is_none(), "{engine}: {run:?}");
    assert_eq!(count(other, table).await, "1", "{engine}");
}

async fn count(session: &mut dyn Session, table: &str) -> String {
    let sql = format!("select count(*) from {table}");
    match session.execute(&sql, 1).await.unwrap() {
        ExecOutcome::Rows(set) => set.rows[0][0].clone().unwrap(),
        other => panic!("`{sql}`: {other:?}"),
    }
}

/// Runs a script that fails after a `commit and chain`, then one that ends with its own
/// `rollback`. The row the first one stored is deleted again.
async fn says_what_was_stored(
    session: Box<dyn Session>,
    config: &ConnectionConfig,
    other: &mut dyn Session,
    table: &str,
) {
    let engine = config.engine;
    let stored: u32 = count(other, table).await.parse().unwrap();
    let mut tab = QueryTab::new(session, config, TxMode::Auto);
    let insert = format!("insert into {table} values (3)");
    let cases = [
        (
            format!("{insert}; commit and chain; {insert}; select no_such_column"),
            "rolled back after the last commit: 1 statement stored",
        ),
        (
            format!("{insert}; rollback"),
            "rolled back: 0 statements stored",
        ),
    ];
    for (script, line) in cases {
        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;

        assert!(
            matches!(run.transaction, Some(TxEnd::RolledBack)),
            "{engine}: {run:?}"
        );
        assert_eq!(run.summary().last().map(String::as_str), Some(line));
        assert_eq!(tab.tx_state(), TxState::Idle, "{engine}");
        let now = count(other, table).await;
        assert_eq!(now, (stored + 1).to_string(), "{engine}: {script}");
    }
    let delete = format!("delete from {table} where id = 3");
    other.execute(&delete, 0).await.unwrap();
}

/// Runs a script that ends with `rollback and chain`, then the same as typed statements
/// of a manual tab, where the chained transaction stays open. `table` is left as it was.
async fn chains(
    session: Box<dyn Session>,
    config: &ConnectionConfig,
    other: &mut dyn Session,
    table: &str,
) {
    let engine = config.engine;
    let stored = count(other, table).await;
    let insert = format!("insert into {table} values (2)");
    let mut tab = QueryTab::new(session, config, TxMode::Manual);

    let script = format!("{insert}; rollback and chain;");
    let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;

    assert!(
        matches!(run.transaction, Some(TxEnd::RolledBack)),
        "{engine}: {run:?}"
    );
    assert_eq!(tab.tx_state(), TxState::Idle, "{engine}");
    assert_eq!(count(other, table).await, stored, "{engine}");

    for sql in [&insert, "rollback and chain", &insert] {
        let result = tab.run_statement(sql, &ParamValues::new()).await;
        assert!(result.outcome.is_ok(), "{engine}: {result:?}");
    }
    assert_eq!(tab.tx_state(), TxState::InTransaction, "{engine}");
    // It also replaces a transaction a statement failed in.
    let params = ParamValues::new();
    let failed = tab.run_statement("select no_such_column", &params).await;
    assert!(failed.outcome.is_err(), "{engine}: {failed:?}");
    for sql in ["rollback and chain", &insert] {
        let result = tab.run_statement(sql, &params).await;
        assert!(result.outcome.is_ok(), "{engine}: {result:?}");
    }
    assert_eq!(tab.tx_state(), TxState::InTransaction, "{engine}");
    // The last insert is in the chained transaction, not stored by itself.
    assert_eq!(count(other, table).await, stored, "{engine}");
    tab.rollback().await.unwrap();
    assert_eq!(count(other, table).await, stored, "{engine}");
}

/// SQLite refuses a `begin` inside the script's transaction, so its script has none.
#[tokio::test]
async fn sqlite_reports_it() {
    let config = sqlite_config("script-commit");
    let mut other = sqlite(&config).await;
    other.execute("create table t (id int)", 0).await.unwrap();

    let session = sqlite(&config).await;
    commits(session, &config, other.as_mut(), "t", "").await;

    // SQLite has no `and chain`: only the script's own `rollback` is left to check.
    let mut tab = QueryTab::new(sqlite(&config).await, &config, TxMode::Auto);
    let script = "insert into t values (3); rollback";
    let run = tab.run_script(script, ScriptMode::SingleTransaction).await;

    assert!(
        matches!(run.transaction, Some(TxEnd::RolledBack)),
        "{run:?}"
    );
    assert_eq!(count(other.as_mut(), "t").await, "1");
}

#[tokio::test(flavor = "multi_thread")]
async fn postgres_reports_it() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let schema = format!("df_it_script_commit_{}", std::process::id());
    let table = format!("{schema}.t");
    let _guard = DropGuard::schema(&schema);
    let mut other = pg(&config, &password).await;
    for sql in [
        format!("drop schema if exists {schema} cascade"),
        format!("create schema {schema}"),
        format!("create table {table} (id int)"),
    ] {
        other.execute(&sql, 0).await.unwrap();
    }

    let session = pg(&config, &password).await;
    commits(session, &config, other.as_mut(), &table, "begin;").await;
    let session = pg(&config, &password).await;
    chains(session, &config, other.as_mut(), &table).await;
    let session = pg(&config, &password).await;
    says_what_was_stored(session, &config, other.as_mut(), &table).await;
}

#[tokio::test]
async fn mysql_reports_it() {
    let _turn = shared_turn().await;
    let Some((config, password)) = mysql::test_server(false) else {
        return;
    };
    let Some((table, _cleanup, mut other)) = table("script_commit", "(id int)").await else {
        return;
    };

    let connect = async || {
        let session = df_driver_mysql::connect(&config, Some(&password)).await;
        Box::new(session.expect("connects"))
    };
    commits(connect().await, &config, &mut other, &table, "begin;").await;
    chains(connect().await, &config, &mut other, &table).await;
    says_what_was_stored(connect().await, &config, &mut other, &table).await;
}
