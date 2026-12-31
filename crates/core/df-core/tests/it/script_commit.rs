//! A script in one transaction that ends with its own `commit`, on a real server. The
//! SQLite test uses a file of its own; a server's runs when its `DF_TEST_*_PORT` is set.

use df_core::{QueryTab, ScriptMode, TxEnd, TxMode};
use df_driver_api::{ConnectionConfig, ExecOutcome, Session};

use crate::failed_commit::{pg, pg_config, sqlite, sqlite_config};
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
    let count = format!("select count(*) from {table}");
    let ExecOutcome::Rows(set) = other.execute(&count, 1).await.unwrap() else {
        panic!("{engine}: `{count}` returned no rows");
    };
    assert_eq!(set.rows[0][0].as_deref(), Some("1"), "{engine}");
}

/// SQLite refuses a `begin` inside the script's transaction, so its script has none.
#[tokio::test]
async fn sqlite_reports_it() {
    let config = sqlite_config("script-commit");
    let mut other = sqlite(&config).await;
    other.execute("create table t (id int)", 0).await.unwrap();

    let session = sqlite(&config).await;
    commits(session, &config, other.as_mut(), "t", "").await;
}

#[tokio::test]
async fn postgres_reports_it() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let schema = format!("df_it_script_commit_{}", std::process::id());
    let table = format!("{schema}.t");
    let drop = format!("drop schema if exists {schema} cascade");
    let mut other = pg(&config, &password).await;
    for sql in [
        drop.clone(),
        format!("create schema {schema}"),
        format!("create table {table} (id int)"),
    ] {
        other.execute(&sql, 0).await.unwrap();
    }

    let session = pg(&config, &password).await;
    commits(session, &config, other.as_mut(), &table, "begin;").await;

    other.execute(&drop, 0).await.unwrap();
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

    let session = df_driver_mysql::connect(&config, Some(&password)).await;
    let session = Box::new(session.expect("connects"));
    commits(session, &config, &mut other, &table, "begin;").await;
}
