//! Driver tests against a real server. They run when `DF_TEST_MYSQL_PORT` is set (locally
//! the `dfaudit-mysql` container) and are skipped otherwise. They create temporary
//! tables where they can; other objects carry the process id and are dropped.
//!
//! Variables: `DF_TEST_MYSQL_HOST` (127.0.0.1), `DF_TEST_MYSQL_PORT`,
//! `DF_TEST_MYSQL_USER`, `DF_TEST_MYSQL_PASSWORD`, `DF_TEST_MYSQL_DB`.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::time::{Duration, Instant};

use df_driver_api::{ErrorKind, ExecOutcome, Param, RoutineKind, RowSet, SchemaObjects, Session};
use df_driver_mysql::{MySqlSession, connect};
use support::{DropOnExit, connect_test, run, session, test_server, var};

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
    let params = [Some(Param::Text("x' or '1'='1".to_owned())), None];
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

#[tokio::test]
async fn a_text_parameter_finds_exactly_its_bigint_row() {
    let Some(mut s) = session().await else { return };
    run(
        &mut s,
        "create temporary table df_it_big (id bigint primary key)",
    )
    .await;
    // Neighbours that are the same number as a double.
    run(
        &mut s,
        "insert into df_it_big values (9007199254740992), (9007199254740993)",
    )
    .await;
    let sql = "delete from df_it_big where id = ?";
    let params = [Some(Param::Text("9007199254740993".to_owned()))];
    let deleted = s.execute_with_params(sql, &params, 0).await.unwrap();
    assert_eq!(deleted, ExecOutcome::Command { rows_affected: 1 });
    let left = one(&mut s, "select id from df_it_big").await;
    assert_eq!(left.as_deref(), Some("9007199254740992"));
}

#[tokio::test]
async fn describes_a_keyed_table() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let parent = format!("df_it_parent_{}", std::process::id());
    let child = format!("df_it_child_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {child}"), format!("table {parent}")]);
    run(
        &mut s,
        &format!("create table {parent} (a int, b int, primary key (b, a))"),
    )
    .await;
    // The unique key and the foreign key share a name, which MySQL allows.
    run(
        &mut s,
        &format!(
            "create table {child} (id int auto_increment primary key, a int not null, \
             b int, state enum('new', 'it''s', 'a\\\\b') not null, label varchar(20), \
             unique key `{child}_ref` (label), key by_state (state), key by_ref (b, a), \
             constraint `{child}_ref` foreign key (b, a) references {parent} (b, a))"
        ),
    )
    .await;

    let details = s.describe_table(&database, &child).await.unwrap();

    let columns: Vec<(&str, &str, bool)> = details
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str(), c.nullable))
        .collect();
    assert_eq!(columns[0], ("id", "int", false));
    assert_eq!(columns[1], ("a", "int", false));
    assert_eq!(columns[2], ("b", "int", true));
    assert_eq!(columns[4], ("label", "varchar(20)", true));
    assert_eq!(details.columns[3].enum_labels, ["new", "it's", "a\\b"]);
    let keys: Vec<(bool, Vec<&str>)> = details
        .keys
        .iter()
        .map(|k| (k.primary, k.columns.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(keys.contains(&(true, vec!["id"])), "{keys:?}");
    assert!(keys.contains(&(false, vec!["label"])), "{keys:?}");
    let [foreign] = details.foreign_keys.as_slice() else {
        panic!("{:?}", details.foreign_keys);
    };
    assert_eq!(foreign.columns, ["b", "a"]);
    assert_eq!(foreign.referenced_schema, database);
    assert_eq!(foreign.referenced_table, parent);
    assert_eq!(foreign.referenced_columns, ["b", "a"]);
    let indexes: Vec<(&str, bool)> = details
        .indexes
        .iter()
        .map(|i| (i.name.as_str(), i.unique))
        .collect();
    assert!(indexes.contains(&("PRIMARY", true)), "{indexes:?}");
    assert!(indexes.contains(&("by_state", false)), "{indexes:?}");
    assert_eq!(details.row_locator, None);
}

#[tokio::test]
async fn a_keyless_table_has_no_key_and_no_row_locator() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let table = format!("df_it_keyless_{}", std::process::id());
    run(&mut s, &format!("drop table if exists {table}")).await;
    run(
        &mut s,
        &format!("create table {table} (label varchar(20), qty int)"),
    )
    .await;

    let details = s.describe_table(&database, &table).await.unwrap();
    run(&mut s, &format!("drop table {table}")).await;

    assert_eq!(details.columns.len(), 2);
    assert_eq!(details.keys, []);
    assert_eq!(details.primary_key(), None);
    assert_eq!(details.row_locator, None);
    let missing = s.describe_table(&database, &table).await.unwrap();
    assert_eq!(missing.columns, []);
}

#[tokio::test]
async fn lists_a_databases_tables_views_and_routines() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    // The database may hold anything else, or nothing: only these names are asserted.
    let prefix = format!("df_it_{}_", std::process::id());
    let name = |suffix: &str| format!("{prefix}{suffix}");
    let [first, second, partitioned] = ["a_table", "b_table", "c_partitioned"].map(name);
    let view = name("view");
    let procedures = ["a_procedure", "c_procedure"].map(name);
    // With binary logging on, creating a function takes `SUPER` or
    // `log_bin_trust_function_creators`, so this one is asked for.
    let function = std::env::var_os("DF_TEST_MYSQL_CREATE_FUNCTION").map(|_| name("b_function"));
    let mut created = vec![
        format!("view {view}"),
        format!("procedure {}", procedures[0]),
        format!("procedure {}", procedures[1]),
        format!("table {first}"),
        format!("table {second}"),
        format!("table {partitioned}"),
    ];
    created.extend(function.iter().map(|f| format!("function {f}")));
    let _cleanup = DropOnExit::new(created);
    // Created against name order, so the order listed is the query's.
    run(
        &mut s,
        &format!("create table {partitioned} (id int) partition by hash (id) partitions 2"),
    )
    .await;
    run(&mut s, &format!("create table {second} (id int)")).await;
    run(&mut s, &format!("create table {first} (id int)")).await;
    run(&mut s, &format!("create view {view} as select 1 as one")).await;
    for procedure in procedures.iter().rev() {
        run(&mut s, &format!("create procedure {procedure}() select 1")).await;
    }
    if let Some(function) = &function {
        let create = format!("create function {function}() returns int deterministic return 1");
        run(&mut s, &create).await;
    }
    s.take_sent();

    let objects = s.list_schema(&database).await.unwrap();

    let tables: Vec<_> = objects
        .tables
        .iter()
        .filter(|t| t.name.starts_with(&prefix))
        .map(|t| (t.name.as_str(), t.partitioned, t.partitions.len()))
        .collect();
    assert_eq!(
        tables,
        [
            (first.as_str(), false, 0),
            (second.as_str(), false, 0),
            (partitioned.as_str(), true, 0),
        ]
    );
    let views: Vec<_> = objects
        .views
        .iter()
        .filter(|n| n.starts_with(&prefix))
        .collect();
    assert_eq!(views, [&view]);
    let routines: Vec<_> = objects
        .routines
        .iter()
        .filter(|r| r.name.starts_with(&prefix))
        .map(|r| (r.name.as_str(), r.kind, r.arguments.as_str()))
        .collect();
    let [a, c] = procedures
        .each_ref()
        .map(|p| (p.as_str(), RoutineKind::Procedure, ""));
    let mut expected = vec![a, c];
    if let Some(function) = &function {
        expected.insert(1, (function.as_str(), RoutineKind::Function, ""));
    }
    assert_eq!(routines, expected);
    assert!(objects.materialized_views.is_empty());
    // The database's name is bound, never written into a statement.
    assert!(s.take_sent().iter().all(|sql| !sql.contains(&database)));
}

#[tokio::test]
async fn a_database_that_does_not_exist_lists_nothing() {
    let Some(mut s) = session().await else { return };
    let objects = s.list_schema("df_it_no_such_database").await.unwrap();
    assert_eq!(objects, SchemaObjects::default());
}
