//! Driver tests against a real server. They run when `DF_TEST_PG_PORT` is set (CI
//! starts a `postgres:17` service; locally the `dfaudit-pg-a` container works) and are
//! skipped otherwise. Each test works in its own schema and drops it.
//!
//! Variables: `DF_TEST_PG_HOST` (127.0.0.1), `DF_TEST_PG_PORT`, `DF_TEST_PG_USER`,
//! `DF_TEST_PG_PASSWORD`, `DF_TEST_PG_DB`.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::{Duration, Instant};

use df_driver_api::{
    ConnectionConfig, Engine, ErrorKind, ExecOutcome, Param, RoutineKind, Session, SslMode,
};
use df_driver_postgres::{PgSession, connect};

async fn session() -> Option<PgSession> {
    connect_test(false).await
}

async fn connect_test(read_only: bool) -> Option<PgSession> {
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
        read_only,
        ssl_mode: SslMode::Disable,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

async fn run(session: &mut PgSession, sql: &str) -> ExecOutcome {
    session
        .execute(sql, 100)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"))
}

fn rows(outcome: ExecOutcome) -> Vec<Vec<Option<String>>> {
    match outcome {
        ExecOutcome::Rows(set) => set.rows,
        ExecOutcome::Command { .. } => panic!("expected rows"),
    }
}

#[tokio::test]
async fn decodes_values_as_the_server_prints_them() {
    let Some(mut s) = session().await else { return };
    let values = rows(
        run(
            &mut s,
            "select 10849.60::numeric(14,2), -0.0012::numeric, null::int, true, 'x'::text, \
             '\\xdead'::bytea, '{\"a\": 1}'::jsonb, date '2025-01-02', \
             timestamptz '2025-01-02 03:04:05+00'",
        )
        .await,
    );
    let text: Vec<Option<&str>> = values[0].iter().map(|v| v.as_deref()).collect();
    assert_eq!(
        text,
        [
            Some("10849.60"),
            Some("-0.0012"),
            None,
            Some("t"),
            Some("x"),
            Some("\\xdead"),
            Some("{\"a\": 1}"),
            Some("2025-01-02"),
            Some("2025-01-02 03:04:05+00"),
        ]
    );
}

#[tokio::test]
async fn stops_reading_after_max_rows() {
    let Some(mut s) = session().await else { return };
    let ExecOutcome::Rows(set) = s
        .execute("select generate_series(1, 100000)", 10)
        .await
        .unwrap()
    else {
        panic!("expected rows");
    };
    assert_eq!(set.rows.len(), 10);
    assert!(set.has_more);
    // The session stays usable after the rest was discarded.
    assert_eq!(
        rows(run(&mut s, "select 2").await),
        [[Some("2".to_owned())]]
    );
}

#[tokio::test]
async fn scan_reads_batches_until_the_result_ends() {
    let Some(mut s) = session().await else { return };
    let mut stream = s
        .scan("select g from generate_series(1, 2500) g")
        .await
        .unwrap();
    assert_eq!(stream.columns()[0].name, "g");
    let mut sizes = Vec::new();
    for _ in 0..5 {
        sizes.push(stream.next_batch(1000).await.unwrap().len());
    }
    // Asking again after the end keeps answering with an empty batch.
    assert_eq!(sizes, [1000, 1000, 500, 0, 0]);
    drop(stream);
    assert_eq!(
        rows(run(&mut s, "select 1").await),
        [[Some("1".to_owned())]]
    );
}

#[tokio::test]
async fn cancel_stops_the_statement_and_keeps_the_session() {
    let Some(mut s) = session().await else { return };
    let canceller = s.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let err = s.execute("select pg_sleep(30)", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert_eq!(err.code.as_deref(), Some("57014"));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        rows(run(&mut s, "select 1").await),
        [[Some("1".to_owned())]]
    );
}

#[tokio::test]
async fn parameters_are_bound_as_values_of_the_placeholder_type() {
    let Some(mut s) = session().await else { return };
    let sql = "select $1::int + 1, $2::text, $3::text is null";
    let text = |v: &str| Some(Param::Text(v.to_owned()));
    let params = [text("41"), text("x' or '1'='1"), None];
    let outcome = s.execute_with_params(sql, &params, 10).await.unwrap();
    assert_eq!(
        rows(outcome),
        [[
            Some("42".to_owned()),
            Some("x' or '1'='1".to_owned()),
            Some("t".to_owned())
        ]]
    );
    assert_eq!(s.take_sent(), [sql]);
}

#[tokio::test]
async fn notices_are_kept_in_order_until_taken() {
    let Some(mut s) = session().await else { return };
    run(
        &mut s,
        "do $$ begin raise notice 'first'; raise warning 'second'; end $$",
    )
    .await;
    assert_eq!(s.take_notices(), ["first", "second"]);
    run(&mut s, "select 1").await;
    assert!(s.take_notices().is_empty());
}

#[tokio::test]
async fn a_read_only_session_is_refused_writes_by_the_server() {
    let Some(mut s) = connect_test(true).await else {
        return;
    };
    let err = s
        .execute("create temporary table t_read_only (id int)", 1)
        .await
        .unwrap_err();
    assert_eq!(err.code.as_deref(), Some("25006"));
    assert_eq!(
        rows(run(&mut s, "show default_transaction_read_only").await),
        [[Some("on".to_owned())]]
    );
}

#[tokio::test]
async fn server_errors_keep_code_and_position() {
    let Some(mut s) = session().await else { return };
    let err = s.execute("select no_such_column", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(err.code.as_deref(), Some("42703"));
    assert_eq!(err.position, Some(8));
}

#[tokio::test]
async fn lists_user_schemas_without_system_ones() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_schemas_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    run(&mut s, &format!("create schema {schema}")).await;
    // A temporary table creates this session's pg_temp_N schema, which must stay hidden.
    run(&mut s, "create temporary table df_it_tmp (id int)").await;

    let schemas = s.list_schemas().await.unwrap();
    let system = s.list_system_schemas().await.unwrap();
    assert_eq!(system, ["information_schema", "pg_catalog"]);
    run(&mut s, &format!("drop schema {schema} cascade")).await;
    assert!(schemas.contains(&schema), "{schemas:?}");
    assert!(schemas.contains(&"public".to_owned()), "{schemas:?}");
    assert!(
        schemas
            .iter()
            .all(|n| !n.starts_with("pg_") && n != "information_schema"),
        "{schemas:?}"
    );
    let mut sorted = schemas.clone();
    sorted.sort();
    assert_eq!(schemas, sorted);
}

#[tokio::test]
async fn lists_names_then_describes_a_table() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    run(&mut s, &format!("create schema {schema}")).await;
    for ddl in [
        "create table {s}.parent (id int primary key, code text unique)",
        "create table {s}.child (id int primary key, parent_id int references {s}.parent (id))",
        "create index child_parent_idx on {s}.child (parent_id)",
        "create table {s}.events (at date not null) partition by range (at)",
        "create table {s}.events_2025 partition of {s}.events for values from ('2025-01-01') to ('2026-01-01')",
        "create view {s}.v_parent as select id from {s}.parent",
        "create materialized view {s}.mv_parent as select id from {s}.parent",
        // Two overloads, created against the order their arguments sort in.
        "create function {s}.answer(text, int) returns int language sql return 42",
        "create function {s}.answer(n int) returns int language sql return n",
        "create procedure {s}.tidy(n int) language sql as 'select n'",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }

    let objects = s.list_schema(&schema).await.unwrap();
    let listing = s.take_sent();
    let names: Vec<&str> = objects.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["child", "events", "parent"]);
    assert_eq!(objects.tables[1].partitions, ["events_2025"]);
    assert_eq!(objects.views, ["v_parent"]);
    assert_eq!(objects.materialized_views, ["mv_parent"]);
    let routines: Vec<_> = objects
        .routines
        .iter()
        .map(|r| (r.name.as_str(), r.kind, r.arguments.as_str()))
        .collect();
    assert_eq!(
        routines,
        [
            ("answer", RoutineKind::Function, "n integer"),
            ("answer", RoutineKind::Function, "text, integer"),
            ("tidy", RoutineKind::Procedure, "IN n integer"),
        ]
    );
    assert!(listing.iter().all(|sql| !sql.contains("pg_attribute")));

    let child = s.describe_table(&schema, "child").await.unwrap();
    assert_eq!(child.columns.len(), 2);
    assert_eq!(
        child.primary_key().map(|k| k.columns.clone()),
        Some(vec!["id".to_owned()])
    );
    assert_eq!(child.foreign_keys[0].referenced_table, "parent");
    assert_eq!(child.foreign_keys[0].columns, ["parent_id"]);
    assert_eq!(child.indexes.len(), 2);
    let parent = s.describe_table(&schema, "parent").await.unwrap();
    assert_eq!(parent.keys.len(), 2);

    run(&mut s, &format!("drop schema {schema} cascade")).await;
}

#[tokio::test]
async fn reads_the_definitions_to_edit() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_def_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    for ddl in [
        "create schema {s}",
        "create table {s}.\"Order\" (a int, b text)",
        "create index \"By A\" on {s}.\"Order\" using btree (a desc, lower(b)) where a > 0",
        "comment on index {s}.\"By A\" is 'sorted'",
        "create view {s}.v with (security_barrier=true) as select a from {s}.\"Order\"",
        "create function {s}.twice(n int) returns int language sql as 'select n * 2'",
        "create materialized view {s}.m with (fillfactor=70) as select a from {s}.\"Order\"",
        "comment on materialized view {s}.m is 'kept'",
        "create view {s}.on_view as select a from {s}.v where a in (select a from {s}.v)",
        "create schema {s}_other",
        "create table {s}_other.far (a int)",
        "create view {s}.across as select f.a from {s}_other.far f join {s}.m using (a)",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }

    let index = s.describe_index(&schema, "By A").await.unwrap().unwrap();
    let view = s.describe_view(&schema, "v").await.unwrap().unwrap();
    let materialized = s.describe_view(&schema, "m").await.unwrap().unwrap();
    let on_view = s.describe_view(&schema, "on_view").await.unwrap().unwrap();
    let across = s.describe_view(&schema, "across").await.unwrap().unwrap();
    let source = s
        .routine_source(&format!("{schema}.twice(integer)"))
        .await
        .unwrap();
    let missing_index = s.describe_index(&schema, "v").await.unwrap();
    let missing_view = s.describe_view(&schema, "Order").await.unwrap();
    let missing_routine = s.routine_source(&format!("{schema}.none()")).await;
    run(
        &mut s,
        &format!("drop schema {schema}, {schema}_other cascade"),
    )
    .await;

    assert_eq!(index.table, "Order");
    assert_eq!(index.method, "btree");
    assert_eq!(index.elements, "(a DESC, lower(b)) WHERE (a > 0)");
    assert_eq!(index.comment.as_deref(), Some("sorted"));
    assert!(!index.unique && !index.clustered && !index.replica_identity);
    assert_eq!(index.tablespace, None);
    assert!(view.source.contains("\"Order\""), "{}", view.source);
    assert_eq!(view.options, ["security_barrier=true"]);
    assert_eq!(view.comment, None);
    assert!(!view.materialized && materialized.materialized);
    assert_eq!(materialized.options, ["fillfactor=70"]);
    assert_eq!(materialized.comment.as_deref(), Some("kept"));
    let reads = |relations: &[(&str, &str)]| -> Vec<(String, String)> {
        relations
            .iter()
            .map(|(suffix, name)| (format!("{schema}{suffix}"), (*name).to_owned()))
            .collect()
    };
    assert_eq!(view.reads, reads(&[("", "Order")]));
    assert_eq!(materialized.reads, reads(&[("", "Order")]));
    assert_eq!(on_view.reads, reads(&[("", "v")]));
    assert_eq!(across.reads, reads(&[("", "m"), ("_other", "far")]));
    assert!(source.starts_with("CREATE OR REPLACE FUNCTION"), "{source}");
    assert!(source.contains("select n * 2"), "{source}");
    assert_eq!(missing_index, None);
    assert_eq!(missing_view, None);
    assert_eq!(missing_routine.unwrap_err().code.as_deref(), Some("42883"));
}

#[tokio::test]
async fn reads_index_elements_behind_quoted_and_partitioned_prefixes() {
    let Some(mut s) = session().await else { return };
    let schema = format!("Df It Idx {}", std::process::id());
    let quoted = format!("\"{schema}\"");
    run(&mut s, &format!("drop schema if exists {quoted} cascade")).await;
    for ddl in [
        "create schema {s}",
        "create table {s}.\"Order Items\" (\"Unit Price\" int)",
        "create unique index \"By Price\" on {s}.\"Order Items\" (\"Unit Price\")",
        "create table {s}.\"Sales Log\" (at date, total int) partition by range (at)",
        "create table {s}.\"Sales 2025\" partition of {s}.\"Sales Log\" \
         for values from ('2025-01-01') to ('2026-01-01')",
        "create index \"By Day\" on {s}.\"Sales Log\" (at desc) where total > 0",
    ] {
        run(&mut s, &ddl.replace("{s}", &quoted)).await;
    }

    let plain = s.describe_index(&schema, "By Price").await;
    let partitioned = s.describe_index(&schema, "By Day").await;
    run(&mut s, &format!("drop schema {quoted} cascade")).await;

    let plain = plain.unwrap().unwrap();
    assert_eq!(plain.table, "Order Items");
    assert_eq!(plain.elements, "(\"Unit Price\")");
    let partitioned = partitioned.unwrap().unwrap();
    assert_eq!(partitioned.table, "Sales Log");
    assert_eq!(partitioned.elements, "(at DESC) WHERE (total > 0)");
}

#[tokio::test]
async fn describes_enum_labels_and_the_row_locator() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_loc_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    for ddl in [
        "create schema {s}",
        "create type {s}.mood as enum ('sad', 'ok', 'happy')",
        "create table {s}.keyless (label text, mood {s}.mood)",
        "create table {s}.parts (at date) partition by range (at)",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }

    let keyless = s.describe_table(&schema, "keyless").await.unwrap();
    assert_eq!(keyless.row_locator.as_deref(), Some("ctid"));
    assert!(keyless.columns[0].enum_labels.is_empty());
    assert_eq!(keyless.columns[1].enum_labels, ["sad", "ok", "happy"]);
    let parts = s.describe_table(&schema, "parts").await.unwrap();
    assert_eq!(parts.row_locator, None);

    run(&mut s, &format!("drop schema {schema} cascade")).await;
}

#[tokio::test]
async fn a_row_locator_read_as_text_binds_back_to_exactly_one_row() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_tid_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    run(&mut s, &format!("create schema {schema}")).await;
    let table = format!("{schema}.t");
    run(&mut s, &format!("create table {table} (label text)")).await;
    run(
        &mut s,
        &format!("insert into {table} values ('dup'), ('dup')"),
    )
    .await;

    let located = rows(run(&mut s, &format!("select ctid, * from {table}")).await);
    assert_eq!(located[0][0].as_deref(), Some("(0,1)"));
    let update = format!("update {table} set label = $1 where ctid = $2");
    let params = [
        Some(Param::Text("one".to_owned())),
        located[0][0].clone().map(Param::Text),
    ];
    let outcome = s.execute_with_params(&update, &params, 0).await.unwrap();
    assert_eq!(outcome, ExecOutcome::Command { rows_affected: 1 });

    let labels = rows(run(&mut s, &format!("select label from {table} order by label")).await);
    assert_eq!(labels, [[Some("dup".to_owned())], [Some("one".to_owned())]]);
    run(&mut s, &format!("drop schema {schema} cascade")).await;
}

#[tokio::test]
async fn bytes_are_bound_into_a_bytea_and_nothing_else() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "create temporary table df_it_bytes (data bytea)").await;
    let bytes = [Some(Param::Bytes(vec![0x00, 0x27, 0x5C, 0xFF]))];
    let insert = "insert into df_it_bytes values ($1)";
    let outcome = s.execute_with_params(insert, &bytes, 0).await.unwrap();
    assert_eq!(outcome, ExecOutcome::Command { rows_affected: 1 });
    let stored = rows(run(&mut s, "select data from df_it_bytes").await);
    assert_eq!(stored, [[Some("\\x00275cff".to_owned())]]);

    // An integer would read the same four bytes as its own binary form.
    let sql = "select $1::int";
    assert!(s.execute_with_params(sql, &bytes, 1).await.is_err());
    let after = rows(run(&mut s, "select 1").await);
    assert_eq!(after, [[Some("1".to_owned())]]);
}
