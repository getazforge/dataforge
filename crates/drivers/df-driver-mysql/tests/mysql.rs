//! Driver tests against a real server. They run when `DF_TEST_MYSQL_PORT` is set (locally
//! the `dfaudit-mysql` container) and are skipped otherwise. They only create temporary
//! tables, apart from the one a read-only session must be refused.
//!
//! Variables: `DF_TEST_MYSQL_HOST` (127.0.0.1), `DF_TEST_MYSQL_PORT`,
//! `DF_TEST_MYSQL_USER`, `DF_TEST_MYSQL_PASSWORD`, `DF_TEST_MYSQL_DB`.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::{Duration, Instant};

use df_driver_api::{ConnectionConfig, Engine, ErrorKind, ExecOutcome, RowSet, Session, SslMode};
use df_driver_mysql::{MySqlSession, connect};

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn test_server(read_only: bool) -> Option<(ConnectionConfig, String)> {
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

async fn connect_test(read_only: bool) -> Option<MySqlSession> {
    let (config, password) = test_server(read_only)?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

async fn session() -> Option<MySqlSession> {
    connect_test(false).await
}

async fn run(session: &mut MySqlSession, sql: &str) -> ExecOutcome {
    session
        .execute(sql, 100)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"))
}

fn set(outcome: ExecOutcome) -> RowSet {
    match outcome {
        ExecOutcome::Rows(set) => set,
        ExecOutcome::Command { .. } => panic!("expected rows"),
    }
}

fn texts(row: &[Option<String>]) -> Vec<Option<&str>> {
    row.iter().map(Option::as_deref).collect()
}

async fn one(session: &mut MySqlSession, sql: &str) -> Option<String> {
    set(run(session, sql).await).rows.remove(0).remove(0)
}

#[tokio::test]
async fn connects_and_reports_the_server() {
    let Some(mut s) = session().await else { return };
    let info = s.server_info().await.unwrap();
    assert_eq!(info.product, "MySQL");
    assert!(info.version.starts_with(|c: char| c.is_ascii_digit()));
    assert_eq!(s.take_sent(), ["select version()"]);
}

#[tokio::test]
async fn lists_the_databases_without_the_servers_own() {
    let Some(mut s) = session().await else { return };
    let schemas = s.list_schemas().await.unwrap();
    let database = var("DF_TEST_MYSQL_DB", "shop");
    assert!(schemas.contains(&database), "{schemas:?}");
    for system in ["information_schema", "mysql", "performance_schema", "sys"] {
        assert!(!schemas.iter().any(|name| name == system), "{schemas:?}");
    }
}

#[tokio::test]
async fn a_wrong_password_is_a_connection_error_with_the_servers_code() {
    let Some((config, _)) = test_server(false) else {
        return;
    };
    let err = connect(&config, Some("not-the-password"))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert_eq!(err.code.as_deref(), Some("1045"));
}

#[tokio::test]
async fn decodes_each_type_as_the_server_prints_it() {
    let Some(mut s) = session().await else { return };
    run(
        &mut s,
        "create temporary table df_it_types (i int, u bigint unsigned, d decimal(14,2), \
         f float, g double, v varchar(10), t text, b blob, day date, tm time, \
         dt datetime(3), ts timestamp, j json, n int)",
    )
    .await;
    run(
        &mut s,
        "insert into df_it_types values (-7, 18446744073709551615, 10849.60, 1.5, -0.25, \
         'x', 'long', x'DEAD', '2025-01-02', '-26:03:04', '2025-01-02 03:04:05.060', \
         '2025-01-02 03:04:05', '{\"a\": 1}', null)",
    )
    .await;

    let result = set(run(&mut s, "select * from df_it_types").await);
    assert_eq!(
        texts(&result.rows[0]),
        [
            Some("-7"),
            Some("18446744073709551615"),
            Some("10849.60"),
            Some("1.5"),
            Some("-0.25"),
            Some("x"),
            Some("long"),
            Some("0xDEAD"),
            Some("2025-01-02"),
            Some("-26:03:04"),
            Some("2025-01-02 03:04:05.060"),
            Some("2025-01-02 03:04:05"),
            Some("{\"a\": 1}"),
            None,
        ]
    );
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(
        types,
        [
            "int",
            "bigint unsigned",
            "decimal",
            "float",
            "double",
            "varchar",
            "text",
            "blob",
            "date",
            "time",
            "datetime",
            "timestamp",
            "json",
            "int",
        ]
    );
}

#[tokio::test]
async fn stops_after_max_rows_and_counts_matched_rows() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "create temporary table df_it_rows (id int)").await;
    let inserted = run(&mut s, "insert into df_it_rows values (1), (2), (3)").await;
    assert_eq!(inserted, ExecOutcome::Command { rows_affected: 3 });
    let unchanged = run(&mut s, "update df_it_rows set id = id").await;
    assert_eq!(unchanged, ExecOutcome::Command { rows_affected: 3 });

    let limited = set(s
        .execute("select id from df_it_rows order by id", 2)
        .await
        .unwrap());
    assert_eq!(limited.rows.len(), 2);
    assert!(limited.has_more);
    assert_eq!(one(&mut s, "select 2").await.as_deref(), Some("2"));
}

#[tokio::test]
async fn parameters_are_bound_as_values() {
    let Some(mut s) = session().await else { return };
    let sql = "select concat(?, '!'), ? is null";
    let params = [Some("x' or '1'='1".to_owned()), None];
    let result = set(s.execute_with_params(sql, &params, 10).await.unwrap());
    assert_eq!(texts(&result.rows[0]), [Some("x' or '1'='1!"), Some("1")]);
    assert_eq!(s.take_sent(), [sql]);

    let err = s.execute_with_params(sql, &[], 10).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    // A `:name` nobody gave a value to is refused without losing the session.
    let err = s.execute("select :id", 10).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn a_statement_missing_a_value_is_refused_and_the_session_stays() {
    let Some(mut s) = session().await else { return };
    for sql in ["select ?", "select :id"] {
        let err = s.execute(sql, 10).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Server, "{sql}: {err}");
        assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));

        let err = s.scan(sql).await.err().expect("refused");
        assert_eq!(err.kind, ErrorKind::Server, "{sql}: {err}");
        assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
    }
    let err = s
        .execute_with_params("select ?", &[None, None], 10)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn scan_reads_batches_until_the_result_ends() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "set session cte_max_recursion_depth = 3000").await;
    let sql = "with recursive g (n) as (select 1 union all select n + 1 from g where n < 2500) \
               select n from g";
    let mut stream = s.scan(sql).await.unwrap();
    assert_eq!(stream.columns()[0].name, "n");
    let mut sizes = Vec::new();
    for _ in 0..5 {
        sizes.push(stream.next_batch(1000).await.unwrap().len());
    }
    assert_eq!(sizes, [1000, 1000, 500, 0, 0]);
    drop(stream);

    // A stream dropped half way leaves the session usable.
    let mut stream = s.scan(sql).await.unwrap();
    assert_eq!(stream.next_batch(10).await.unwrap().len(), 10);
    drop(stream);
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn statements_the_server_cannot_prepare_still_run() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "begin").await;
    run(&mut s, "rollback").await;
}

#[tokio::test]
async fn a_second_statement_in_the_same_text_is_refused() {
    let Some(mut s) = session().await else { return };
    for sql in ["select 1; select 2", "begin; select 2"] {
        let err = s.execute(sql, 10).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Server, "{sql}: {err}");
    }
}

#[tokio::test]
async fn local_infile_is_refused() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "create temporary table df_it_infile (line text)").await;
    let load = "load data local infile 'Cargo.toml' into table df_it_infile";
    assert!(s.execute(load, 1).await.is_err());
}

#[tokio::test]
async fn cancel_stops_the_statement_and_keeps_the_session() {
    let Some(mut s) = session().await else { return };
    let canceller = s.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let err = s.execute("select sleep(10)", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn server_errors_keep_code_and_message() {
    let Some(mut s) = session().await else { return };
    let err = s.execute("select no_such_column", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(err.code.as_deref(), Some("1054"));
    assert!(err.message.contains("no_such_column"), "{err}");
}

#[tokio::test]
async fn a_read_only_session_is_refused_writes_by_the_server() {
    let Some(mut s) = connect_test(true).await else {
        return;
    };
    let table = format!("df_it_read_only_{}", std::process::id());
    let err = s
        .execute(&format!("create table {table} (id int)"), 1)
        .await
        .unwrap_err();
    assert_eq!(err.code.as_deref(), Some("1792"));
}

#[tokio::test]
async fn close_stops_a_busy_session_and_refuses_later_statements() {
    let Some(mut s) = session().await else { return };
    let closer = s.closer();
    let closing = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        closer.close().await;
    });
    let started = Instant::now();
    let err = s.execute("select sleep(10)", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(started.elapsed() < Duration::from_secs(5));
    closing.await.unwrap();
    assert!(s.closer().is_closed());
    let err = s.execute("select 1", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
}
