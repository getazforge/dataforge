//! Opening files, and what a session does with statements.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{TestDb, run};
use df_driver_api::{Engine, ErrorKind, ExecOutcome, Param, RowSet, Session};
use df_driver_sqlite::{SqliteSession, connect};

/// Counts for ever: only a cancel ends it.
const ENDLESS: &str = "\
with recursive n(i) as (select 1 union all select i + 1 from n)
select count(*) from n";

async fn rows(session: &mut SqliteSession, sql: &str) -> RowSet {
    match session.execute(sql, 100).await.unwrap() {
        ExecOutcome::Rows(set) => set,
        ExecOutcome::Command { .. } => panic!("no rows from {sql}"),
    }
}

fn text(value: &str) -> Option<Param> {
    Some(Param::Text(value.to_owned()))
}

fn row(values: &[Option<&str>]) -> Vec<Option<String>> {
    values.iter().map(|v| v.map(str::to_owned)).collect()
}

#[tokio::test]
async fn connects_and_reports_the_library() {
    let db = TestDb::new("connect");
    let mut session = db.connect().await;
    let info = session.server_info().await.unwrap();
    assert_eq!(info.product, "SQLite");
    assert!(info.version.starts_with("3."), "{}", info.version);
    assert_eq!(session.take_sent(), ["select sqlite_version()"]);
    assert!(session.take_sent().is_empty());
    assert!(session.take_notices().is_empty());
}

#[tokio::test]
async fn a_missing_file_is_an_error_and_is_not_created() {
    let db = TestDb::new("missing");
    let mut config = db.config();
    let path = db.dir.join("absent.db");
    config.database = path.to_str().unwrap().to_owned();
    for database in [
        config.database.clone(),
        String::new(),
        ":memory:".to_owned(),
    ] {
        config.database = database;
        let err = connect(&config).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Connection);
    }
    assert!(!path.exists());
}

#[tokio::test]
async fn refuses_another_engine_and_a_file_that_is_no_database() {
    let db = TestDb::new("refused");
    let mut config = db.config();
    config.engine = Engine::Postgres;
    let err = connect(&config).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Unsupported);

    std::fs::write(db.dir.join("test.db"), "plain text, long enough".repeat(20)).unwrap();
    let err = connect(&db.config()).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert_eq!(err.code.as_deref(), Some("26"));
}

#[tokio::test]
async fn a_read_only_session_refuses_to_write() {
    let db = TestDb::new("read-only");
    run(&mut db.connect().await, "create table t (a)").await;
    let mut config = db.config();
    config.read_only = true;
    let mut session = connect(&config).await.unwrap();
    let err = session
        .execute("insert into t values (1)", 1)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    // SQLITE_READONLY
    assert_eq!(err.code.as_deref(), Some("8"));
    assert!(rows(&mut session, "select a from t").await.rows.is_empty());
}

#[tokio::test]
async fn reads_every_value_by_its_own_type() {
    let db = TestDb::new("values");
    let mut session = db.connect().await;
    run(
        &mut session,
        "create table t (i integer, r real, s text, b blob)",
    )
    .await;
    let inserted = run(
        &mut session,
        "insert into t values (-9223372036854775808, 2.0, '', x'00ff'), (null, null, null, null),
         ('not a number', 1.5e300, 'año', zeroblob(3000000))",
    )
    .await;
    assert_eq!(inserted, 3);
    let set = rows(&mut session, "select i, r, s, b, i is null from t").await;
    let types: Vec<&str> = set.columns.iter().map(|c| c.type_name.as_str()).collect();
    assert_eq!(types, ["INTEGER", "REAL", "TEXT", "BLOB", "integer"]);
    assert_eq!(
        set.rows[0],
        row(&[
            Some("-9223372036854775808"),
            Some("2.0"),
            Some(""),
            Some("X'00FF'"),
            Some("0")
        ])
    );
    assert_eq!(set.rows[1], row(&[None, None, None, None, Some("1")]));
    assert_eq!(
        set.rows[2][..3],
        row(&[Some("not a number"), Some("1.5e300"), Some("año")])
    );
    let blob = set.rows[2][3].as_deref().unwrap();
    assert_eq!(blob.len(), 2 * 3_000_000 + 3);
    assert!(blob.starts_with("X'0000") && blob.ends_with("00'"));
}

#[tokio::test]
async fn names_untyped_columns_by_their_first_value() {
    let db = TestDb::new("untyped");
    let mut session = db.connect().await;
    // The first row is NULL in all but `d`; `e` never has a value.
    let sql = "select column1 as a, column2 as b, column3 as c, column4 as d, null as e
        from (values (null, null, null, x'00'), (1, 1.5, 'x', 2), ('y', 2, 3, 4))";
    let named = ["integer", "real", "text", "blob", ""];
    let set = rows(&mut session, sql).await;
    let types: Vec<&str> = set.columns.iter().map(|c| c.type_name.as_str()).collect();
    assert_eq!(types, named);

    let mut stream = session.scan(sql).await.unwrap();
    let types: Vec<&str> = stream
        .columns()
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(types, named);
    // Rows read to name the columns still come in their order and in batches.
    let mut read = stream.next_batch(2).await.unwrap();
    assert_eq!(read.len(), 2);
    read.extend(stream.next_batch(2).await.unwrap());
    assert_eq!(read, set.rows);
    assert!(stream.next_batch(2).await.unwrap().is_empty());
    drop(stream);

    // A failure met while naming is the first batch's.
    let sql = "select abs(column1), null from (values (1), (-9223372036854775807 - 1))";
    let mut stream = session.scan(sql).await.unwrap();
    assert!(stream.next_batch(10).await.is_err());
    assert!(stream.next_batch(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn binds_parameters_as_values() {
    let db = TestDb::new("params");
    let mut session = db.connect().await;
    run(&mut session, "create table t (id integer, note text)").await;
    let hostile = "'); drop table t; --";
    let params = [text("7"), text(hostile)];
    let outcome = session
        .execute_with_params("insert into t values (?1, ?2)", &params, 1)
        .await
        .unwrap();
    assert_eq!(outcome, ExecOutcome::Command { rows_affected: 1 });
    // The column's affinity turns the text into the integer it is compared with.
    let outcome = session
        .execute_with_params(
            "select id, typeof(id), note, ? from t where id = ?",
            &[None, text("7")],
            10,
        )
        .await
        .unwrap();
    let ExecOutcome::Rows(set) = outcome else {
        panic!("no rows");
    };
    assert_eq!(
        set.rows,
        [row(&[Some("7"), Some("integer"), Some(hostile), None])]
    );
    let err = session.execute("select ?1", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
}

#[tokio::test]
async fn binds_bytes_as_a_blob() {
    let db = TestDb::new("bytes");
    let mut session = db.connect().await;
    let bytes = Some(Param::Bytes(vec![0x00, 0xFF]));
    let outcome = session
        .execute_with_params("select typeof(?1), hex(?1)", &[bytes], 1)
        .await
        .unwrap();
    let ExecOutcome::Rows(set) = outcome else {
        panic!("no rows");
    };
    assert_eq!(set.rows, [row(&[Some("blob"), Some("00FF")])]);
}

#[tokio::test]
async fn counts_only_the_rows_a_statement_changed() {
    let db = TestDb::new("counts");
    let mut session = db.connect().await;
    assert_eq!(run(&mut session, "create table t (a)").await, 0);
    assert_eq!(run(&mut session, "insert into t values (1), (2)").await, 2);
    assert_eq!(run(&mut session, "create table u (a)").await, 0);
    assert_eq!(run(&mut session, "update t set a = 0 where a = 9").await, 0);
    assert_eq!(run(&mut session, "-- nothing to run").await, 0);
    // A write that returns more rows than are read still writes them all.
    let set = session
        .execute("insert into u select a from t returning a", 1)
        .await
        .unwrap();
    assert!(matches!(set, ExecOutcome::Rows(set) if set.has_more && set.rows.len() == 1));
    assert_eq!(rows(&mut session, "select a from u").await.rows.len(), 2);
}

#[tokio::test]
async fn reports_a_syntax_error_and_refuses_a_second_statement() {
    let db = TestDb::new("syntax");
    let mut session = db.connect().await;
    let err = session
        .execute("select 'ñ' from from", 1)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(err.code.as_deref(), Some("1"));
    assert!(err.message.contains("syntax error"), "{}", err.message);
    assert_eq!(err.position, Some(17));
    let err = session.execute("select ñ", 1).await.unwrap_err();
    assert_eq!(err.message, "no such column: ñ");
    assert_eq!(err.position, Some(8));

    let err = session
        .execute("create table a (x); create table b (x)", 1)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert!(
        rows(&mut session, "select name from sqlite_master")
            .await
            .rows
            .is_empty()
    );
}

#[tokio::test]
async fn streams_rows_in_batches() {
    let db = TestDb::new("stream");
    let mut session = db.connect().await;
    let sql = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 5000)
               select i from n";
    let capped = session.execute(sql, 10).await.unwrap();
    assert!(matches!(capped, ExecOutcome::Rows(set) if set.has_more && set.rows.len() == 10));

    let mut stream = session.scan(sql).await.unwrap();
    assert_eq!(stream.columns()[0].name, "i");
    let mut sizes = Vec::new();
    let mut last = None;
    loop {
        let batch = stream.next_batch(1024).await.unwrap();
        if batch.is_empty() {
            break;
        }
        sizes.push(batch.len());
        last = batch.last().cloned();
    }
    assert_eq!(sizes, [1024, 1024, 1024, 1024, 904]);
    assert_eq!(last, Some(row(&[Some("5000")])));
    assert!(stream.next_batch(1024).await.unwrap().is_empty());
    drop(stream);

    // A stream left half read frees the session for the next statement.
    let mut stream = session.scan(sql).await.unwrap();
    assert_eq!(stream.next_batch(1).await.unwrap().len(), 1);
    drop(stream);
    assert_eq!(rows(&mut session, "select 1").await.rows.len(), 1);

    let err = session.scan("create table t (a)").await.err().unwrap();
    assert_eq!(err.kind, ErrorKind::Unsupported);
}

#[tokio::test]
async fn cancels_a_long_query_and_stays_open() {
    let db = TestDb::new("cancel");
    let mut session = db.connect().await;
    let canceller = session.canceller();
    let cancel = tokio::spawn(async move {
        // Repeated: a cancel that comes before the statement starts does nothing.
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            canceller.cancel().await.unwrap();
        }
    });
    let err = session.execute(ENDLESS, 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert_eq!(err.code.as_deref(), Some("9"));

    let mut stream = session.scan(ENDLESS).await.unwrap();
    let err = stream.next_batch(1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    drop(stream);

    cancel.abort();
    let _ = cancel.await;
    assert_eq!(
        rows(&mut session, "select 1").await.rows,
        [row(&[Some("1")])]
    );
}

#[tokio::test]
async fn closing_stops_a_running_statement_and_rolls_back() {
    let db = TestDb::new("close");
    let mut session = db.connect().await;
    run(&mut session, "create table t (a)").await;
    run(&mut session, "begin").await;
    run(&mut session, "insert into t values (1)").await;
    let closer = session.closer();
    assert!(!closer.is_closed());
    let (result, ()) = tokio::join!(session.execute(ENDLESS, 1), closer.close());
    assert_eq!(result.unwrap_err().kind, ErrorKind::Connection);
    assert!(closer.is_closed());
    let err = session.execute("select 1", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    let mut other = db.connect().await;
    assert!(rows(&mut other, "select a from t").await.rows.is_empty());
}

#[tokio::test]
async fn closing_frees_a_session_with_an_open_stream() {
    let db = TestDb::new("close-stream");
    let mut session = db.connect().await;
    let closer = session.closer();
    let mut stream = session.scan("select 1").await.unwrap();
    closer.close().await;
    let err = stream.next_batch(1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
}

#[tokio::test]
async fn a_session_starts_with_its_properties() {
    let db = TestDb::new("properties");
    let mut config = db.config();
    for (given, held) in [("on", "1"), ("off", "0")] {
        config.properties = vec![
            ("busy_timeout".to_owned(), "1234".to_owned()),
            ("foreign_keys".to_owned(), given.to_owned()),
        ];
        let mut session = connect(&config).await.unwrap();
        for (pragma, held) in [("busy_timeout", "1234"), ("foreign_keys", held)] {
            let set = rows(&mut session, &format!("pragma {pragma}")).await;
            assert_eq!(set.rows[0][0].as_deref(), Some(held), "{pragma}");
        }
    }
    config.properties = vec![("key".to_owned(), "1".to_owned())];
    let refused = connect(&config).await.err().unwrap();
    assert_eq!(refused.kind, ErrorKind::Unsupported);
}
