//! Importing on MySQL and MariaDB, where they differ from the others: values they would
//! change without a word, and a new table that no rollback takes back. The shared tests
//! are in [`crate::import`], which says when these run.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use df_core::import::{ImportOptions, NewTable, OnError, to_table};
use df_core::transfer::TableId;
use df_core::{CoreError, Format};
use df_driver_api::{Engine, Row, Session};
use tokio::sync::Notify;

use crate::import::{Place, draft, options};
use crate::mysql::support::{DropOnExit, server_of};
use crate::sqlite::grid::database;

/// A new database on each server of the MySQL family there is.
pub(crate) async fn mysql_places(test: &str) -> Vec<Place> {
    let mut places = Vec::new();
    for (engine, allowed) in [
        (Engine::MySql, "DF_TEST_MYSQL_CREATE_DATABASE"),
        (Engine::MariaDb, "DF_TEST_MARIADB_CREATE_DATABASE"),
    ] {
        if std::env::var_os(allowed).is_none() {
            eprintln!("{allowed} is not set; skipping");
            continue;
        }
        let Some(session) = connect(engine).await else {
            continue;
        };
        let schema = format!("df_it_import_{test}_{}", std::process::id());
        let mut place = Place {
            session,
            engine,
            folder: database(&format!("import-{test}-{engine}")).0,
            _source: None,
            _database: Some(DropOnExit::on(engine, [format!("database {schema}")])),
            schema,
        };
        let create = format!("create database {}", place.schema);
        place.run(&create).await;
        places.push(place);
    }
    places
}

async fn connect(engine: Engine) -> Option<Box<dyn Session>> {
    let (config, password) = server_of(engine, false)?;
    let session = df_driver_mysql::connect(&config, Some(&password)).await;
    Some(Box::new(session.expect("connects")))
}

fn row(values: &[&str]) -> Row {
    values.iter().map(|v| Some((*v).to_owned())).collect()
}

fn proposed() -> ImportOptions {
    ImportOptions {
        create: Some(NewTable::Proposed),
        ..options(Format::Csv)
    }
}

async fn tables(place: &mut Place) -> Vec<Row> {
    let schema = &place.schema;
    let sql =
        format!("select table_name from information_schema.tables where table_schema = '{schema}'");
    place.rows(&sql).await
}

#[tokio::test]
async fn every_value_is_kept_as_the_file_has_it() {
    for mut place in mysql_places("exact").await {
        let table = format!("{}.kept", place.schema);
        // What the import does not trust the server's settings for.
        place
            .run("set session sql_mode = 'NO_BACKSLASH_ESCAPES'")
            .await;
        let create = format!(
            "create table {table} (id int auto_increment primary key, ok boolean, \
             price decimal(12,2), born date, at datetime(6), raw varbinary(9), flags bit(9), \
             kind enum('a','2'), note text) character set utf8mb4"
        );
        place.run(&create).await;
        let path = place.write(
            "id,ok,price,born,at,raw,flags,kind,note\n\
             0,true,10.50,2025-01-02,2025-01-02 03:04:05.123456,0x00FF10,0x0101,2,back\\slash \\ :name ? ñ 😀\n\
             1,F,-0.01,1999-12-31,1999-12-31 23:59:59,beef,1,a,\"it's\"\n\
             2,,,,,,,,\n\
             3,1,0,2024-02-29,2024-02-29 00:00:00,0x,0,a,\"\"\n",
        );
        let report = place.import(&path, "kept", options(Format::Csv)).await;
        assert_eq!(report.expect("imports").imported, 4);

        let stored = place
            .rows(&format!(
                "select id, ok, price, born, at, hex(raw), flags + 0, kind, note \
                 from {table} order by id"
            ))
            .await;
        let mut nulls = vec![None; 9];
        nulls[0] = Some("2".to_owned());
        let expected = [
            row(&[
                "0",
                "1",
                "10.50",
                "2025-01-02",
                "2025-01-02 03:04:05.123456",
                "00FF10",
                "257",
                "2",
                "back\\slash \\ :name ? ñ 😀",
            ]),
            row(&[
                "1",
                "0",
                "-0.01",
                "1999-12-31",
                "1999-12-31 23:59:59.000000",
                "62656566",
                "1",
                "a",
                "it's",
            ]),
            nulls,
            row(&[
                "3",
                "1",
                "0.00",
                "2024-02-29",
                "2024-02-29 00:00:00.000000",
                "",
                "0",
                "a",
                "",
            ]),
        ];
        assert_eq!(stored, expected, "{}", place.engine);
    }
}

#[tokio::test]
async fn the_first_row_the_table_would_change_or_refuse_is_told() {
    for mut place in mysql_places("changed").await {
        let table = format!("{}.strict", place.schema);
        let create = format!(
            "create table {table} (n int not null, price decimal(5,2), at datetime, note varchar(3))"
        );
        place.run(&create).await;
        let cases = [
            ("1.5,,,", "line 3, column n, invalid int"),
            (",,,", "line 3, column n, Column 'n' cannot be null"),
            (
                "2,1.005,,",
                "line 3, column price, invalid decimal(5,2) `1.005`",
            ),
            (
                "2,,2025-01-02 03:04:05.7,",
                "line 3, column at, invalid datetime",
            ),
            (
                "2,,2025-02-30,",
                "line 3, column at, Incorrect datetime value",
            ),
            ("2,,,long", "line 3, column note, Data too long"),
            ("99999999999,,,", "line 3, column n, Out of range value"),
            // The server refuses the first of these, and DataForge the second.
            ("2,,,long\n1.5,,,", "line 3, column note, Data too long"),
            ("2,,,long\n1.5", "line 3, column note, Data too long"),
        ];
        for (bad, told) in cases {
            let path = place.write(&format!("n,price,at,note\n1,,,\n{bad}\n4,,,\n"));
            let error = place.import(&path, "strict", options(Format::Csv)).await;
            let error = error.expect_err(bad).to_string();
            let start = format!("no row was imported: {told}");
            assert!(error.starts_with(&start), "{} {bad}: {error}", place.engine);
            let stored = place.rows(&format!("select n from {table}")).await;
            assert_eq!(stored, Vec::<Row>::new(), "{bad}");
        }
    }
}

#[tokio::test]
async fn a_failed_import_drops_the_table_it_made_and_no_other() {
    for mut place in mysql_places("dropped").await {
        let path = place.write("code,ok,price\n1,true,2.50\n2,false,x\n");
        // Its types come from both rows, so nothing is refused.
        let report = place.import(&path, "made", proposed()).await;
        assert_eq!(report.expect("imports").imported, 2);
        let made = format!("select * from {}.made order by code", place.schema);
        let stored = [row(&["1", "1", "2.50"]), row(&["2", "0", "x"])];
        assert_eq!(place.rows(&made).await, stored);

        // The name is taken: the table there is another's.
        let taken = place.import(&path, "made", proposed()).await;
        assert!(
            matches!(taken, Err(CoreError::NothingImported(_))),
            "{taken:?}"
        );
        assert_eq!(place.rows(&made).await, stored);

        let designed = ImportOptions {
            create: Some(NewTable::Designed(Box::new(draft(
                &place.schema,
                "other",
                ["int", "decimal(5,2)"],
            )))),
            columns: vec![Some("code".to_owned()), None, Some("day".to_owned())],
            ..options(Format::Csv)
        };
        let error = place.import(&path, "other", designed).await;
        let error = error.expect_err("x is no number").to_string();
        assert!(
            error.starts_with("no row was imported: line 3, column day"),
            "{error}"
        );
        assert_eq!(tables(&mut place).await, [row(&["made"])]);
    }
}

/// Enough rows for several batches after the first.
fn many_rows() -> String {
    let lines: String = (1..=20_000).map(|n| format!("{n}\n")).collect();
    format!("id\n{lines}")
}

fn made(place: &Place) -> TableId {
    TableId {
        schema: place.schema.clone(),
        table: "made".to_owned(),
    }
}

/// What stops an import is sent until it ends, and so also while the table is dropped.
#[tokio::test]
async fn cancelling_until_it_ends_leaves_no_new_table() {
    for mut place in mysql_places("stopped").await {
        let (path, table) = (place.write(&many_rows()), made(&place));
        let cancel = AtomicBool::new(false);
        let canceller = place.session.canceller();
        let mut progress = |rows| cancel.store(rows > 0, Ordering::Relaxed);
        let import = to_table(
            &mut *place.session,
            place.engine,
            &path,
            &table,
            proposed(),
            &cancel,
            &mut progress,
        );
        let cancelling = async {
            loop {
                tokio::time::sleep(Duration::from_millis(5)).await;
                if cancel.load(Ordering::Relaxed) {
                    canceller.cancel().await.expect("cancels");
                }
            }
        };
        let ended = tokio::select! {
            ended = import => ended,
            () = cancelling => unreachable!("it has no end"),
        };
        assert!(
            matches!(ended, Err(CoreError::ImportCancelled)),
            "{ended:?}"
        );
        assert_eq!(tables(&mut place).await, Vec::<Row>::new());
    }
}

#[tokio::test]
async fn a_lost_connection_leaves_the_new_table_empty_and_says_so() {
    for mut place in mysql_places("lost").await {
        let (path, table) = (place.write(&many_rows()), made(&place));
        let (closer, lost) = (place.session.closer(), Arc::new(Notify::new()));
        let started = lost.clone();
        let closing = tokio::spawn(async move {
            started.notified().await;
            closer.close().await
        });
        let ended = to_table(
            &mut *place.session,
            place.engine,
            &path,
            &table,
            proposed(),
            &AtomicBool::new(false),
            &mut |rows| {
                if rows > 0 {
                    lost.notify_one();
                }
            },
        )
        .await;
        closing.await.expect("closes");
        let error = ended.expect_err("the connection was lost");
        assert!(matches!(error, CoreError::NewTableLeft { .. }), "{error:?}");
        assert!(
            error.to_string().contains("made` is still there"),
            "{error}"
        );

        place.session = connect(place.engine).await.expect("it was there");
        assert_eq!(tables(&mut place).await, [row(&["made"])]);
        let count = format!("select count(*) from {}.made", place.schema);
        assert_eq!(place.rows(&count).await, [row(&["0"])]);
    }
}

#[tokio::test]
async fn an_engine_without_transactions_says_how_many_rows_stay() {
    for mut place in mysql_places("myisam").await {
        let table = format!("{}.plain", place.schema);
        let create = format!("create table {table} (id int primary key) engine = MyISAM");
        place.run(&create).await;
        let path = place.write("id\n1\n2\n1\n4\n");
        let error = place.import(&path, "plain", options(Format::Csv)).await;
        let error = error.expect_err("1 is there twice");
        assert!(
            matches!(error, CoreError::PartlyImported { rows: 2, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("line 4"), "{error}");
        let ids = format!("select id from {table} order by id");
        assert_eq!(place.rows(&ids).await, [row(&["1"]), row(&["2"])]);

        place.run(&format!("delete from {table}")).await;
        let skip = ImportOptions {
            on_error: OnError::SkipAndReport,
            ..options(Format::Csv)
        };
        let report = place.import(&path, "plain", skip).await.expect("imports");
        assert_eq!((report.imported, report.rejected.len()), (3, 1));
    }
}
