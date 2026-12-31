//! Live tests of what a session does beyond running one statement: scans, listing,
//! cancel and close. They are skipped like those of `mssql.rs`, with its variables.

use std::time::{Duration, Instant};

use crate::support::{DropOnExit, catalog_turn, one, run, session, test_server};
use df_driver_api::{ConnectionConfig, ErrorKind, RoutineKind, Session, SslMode};
use df_driver_mssql::connect;

/// 2 500 rows.
const NUMBERS: &str = "with g(n) as (select 1 union all select n + 1 from g where n < 2500) \
     select n from g option (maxrecursion 0)";

#[tokio::test]
async fn scans_rows_in_batches() {
    let Some(mut s) = session().await else { return };
    let mut stream = s.scan(NUMBERS).await.unwrap();
    assert_eq!(stream.columns()[0].name, "n");
    assert_eq!(stream.columns()[0].type_name, "int");
    let mut sizes = Vec::new();
    for _ in 0..5 {
        sizes.push(stream.next_batch(1000).await.unwrap().len());
    }
    assert_eq!(sizes, [1000, 1000, 500, 0, 0]);
    drop(stream);

    // A stream dropped half way leaves the session usable.
    let mut stream = s.scan(NUMBERS).await.unwrap();
    assert_eq!(stream.next_batch(10).await.unwrap().len(), 10);
    drop(stream);
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));

    let err = s.scan("declare @x int").await.err().unwrap();
    assert_eq!(err.kind, ErrorKind::Unsupported);
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn lists_a_schemas_objects_and_hides_the_servers_schemas() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    // The database may hold anything else: only these names are asserted.
    let schema = format!("df_it_{}", std::process::id());
    let _cleanup = DropOnExit::new([
        format!("view {schema}.a_view"),
        format!("procedure {schema}.b_procedure"),
        format!("function {schema}.a_function"),
        format!("table {schema}.a_table"),
        format!("table {schema}.b_table"),
        format!("schema {schema}"),
    ]);
    // `create view`, procedure, function and schema each need a batch of their own.
    for sql in [
        format!("create schema {schema}"),
        format!("create table {schema}.b_table (id int)"),
        format!("create table {schema}.a_table (id int)"),
        format!("create view {schema}.a_view as select 1 as one"),
        format!("create procedure {schema}.b_procedure as select 1"),
        format!("create function {schema}.a_function() returns int as begin return 1 end"),
    ] {
        run(&mut s, &sql).await;
    }

    let schemas = s.list_schemas().await.unwrap();
    assert!(schemas.contains(&schema), "{schemas:?}");
    assert!(schemas.iter().any(|name| name == "dbo"), "{schemas:?}");
    let system = s.list_system_schemas().await.unwrap();
    for name in [
        "sys",
        "INFORMATION_SCHEMA",
        "guest",
        "db_owner",
        "db_datareader",
    ] {
        assert!(!schemas.iter().any(|s| s == name), "{schemas:?}");
        assert!(system.iter().any(|s| s == name), "{system:?}");
    }

    let objects = s.list_schema(&schema).await.unwrap();

    let tables: Vec<_> = objects
        .tables
        .iter()
        .map(|t| (t.name.as_str(), t.partitioned))
        .collect();
    assert_eq!(tables, [("a_table", false), ("b_table", false)]);
    assert_eq!(objects.views, ["a_view"]);
    let routines: Vec<_> = objects
        .routines
        .iter()
        .map(|r| (r.name.as_str(), r.kind, r.arguments.as_str()))
        .collect();
    assert_eq!(
        routines,
        [
            ("a_function", RoutineKind::Function, ""),
            ("b_procedure", RoutineKind::Procedure, ""),
        ]
    );
    let none = s.list_schema("df_it_no_such_schema").await.unwrap();
    assert_eq!(none, Default::default());
}

const WAIT: &str = "waitfor delay '00:00:30'";

/// Far more rows than the client can read before a cancel.
const ENDLESS: &str = "select a.object_id, replicate('x', 500) from sys.all_objects a \
     cross join sys.all_objects b cross join sys.all_objects c";

#[tokio::test]
async fn cancel_stops_a_statement_and_keeps_the_session() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    run(&mut s, "create table #kept (id int)").await;
    for sql in [WAIT, "select 1; waitfor delay '00:00:30'", ENDLESS] {
        let canceller = s.canceller();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            canceller.cancel().await.unwrap();
        });
        let started = Instant::now();
        let err = s.execute(sql, 1).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled, "{sql}: {err}");
        assert!(started.elapsed() < Duration::from_secs(15), "{sql}");
        // The same connection: its temporary table is still there.
        let count = one(&mut s, "select count(*) from #kept").await;
        assert_eq!(count.as_deref(), Some("0"), "{sql}");
    }
}

#[tokio::test]
async fn cancel_stops_a_scan() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    run(&mut s, "create table #kept (id int)").await;
    let canceller = s.canceller();
    let mut stream = s.scan(ENDLESS).await.unwrap();
    assert_eq!(stream.next_batch(100).await.unwrap().len(), 100);
    canceller.cancel().await.unwrap();
    let err = loop {
        if let Err(e) = stream.next_batch(100).await {
            break e;
        }
    };
    assert_eq!(err.kind, ErrorKind::Cancelled, "{err}");
    drop(stream);
    let count = one(&mut s, "select count(*) from #kept").await;
    assert_eq!(count.as_deref(), Some("0"));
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
    let err = s.execute(WAIT, 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(started.elapsed() < Duration::from_secs(5));
    closing.await.unwrap();
    assert!(s.closer().is_closed());
    let err = s.execute("select 1", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
}

/// The server signs its own certificate, so no system root vouches for it.
#[tokio::test]
async fn verify_full_refuses_an_untrusted_certificate() {
    let Some((config, password)) = test_server() else {
        return;
    };
    let config = ConnectionConfig {
        ssl_mode: SslMode::VerifyFull { root_cert: None },
        ..config
    };

    let err = connect(&config, Some(&password)).await.err().unwrap();

    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(err.message.contains("certificate"), "{err}");
    assert!(!err.message.contains("Config::"), "{err}");
}
