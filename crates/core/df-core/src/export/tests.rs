//! Exports to a file through a session that streams a scripted result.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Engine, Row};

use super::*;
use crate::test_session::Scripted;

const INSERT: Format = Format::Insert(Engine::Postgres);
const UPDATE: Format = Format::Update(Engine::Postgres);
const WHERE: Format = Format::Where(Engine::Postgres);

fn columns() -> Vec<Column> {
    ["id", "Note"]
        .map(|name| Column {
            name: name.into(),
            type_name: "text".into(),
        })
        .into()
}

/// `count` rows whose notes go through NULL, the empty string and values to quote.
fn result(count: usize) -> Vec<Row> {
    let notes = [
        None,
        Some(""),
        Some("it's a|b"),
        Some("one\ntwo"),
        Some("ñandú 😀"),
    ];
    (0..count)
        .map(|ix| {
            let note = notes[ix % notes.len()].map(str::to_owned);
            vec![Some(ix.to_string()), note]
        })
        .collect()
}

fn session(rows: Vec<Row>) -> Scripted {
    Scripted {
        result: Some((columns(), rows)),
        ..Default::default()
    }
}

fn file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("df-export-{name}-{}", std::process::id()))
}

fn options(format: Format) -> ExportOptions {
    ExportOptions {
        format,
        header: true,
    }
}

/// The file an export of `rows` writes, and the progress it reported.
async fn exported(name: &str, format: Format, rows: Vec<Row>) -> (String, Vec<u64>) {
    let path = file(name);
    let mut progress = Vec::new();
    let count = rows.len() as u64;
    let written = to_file(
        &mut session(rows),
        "select",
        &path,
        options(format),
        &AtomicBool::new(false),
        &mut |total| progress.push(total),
    )
    .await
    .expect("the export succeeds");
    assert_eq!(written, count);
    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");
    (text, progress)
}

#[tokio::test]
async fn markdown_writes_one_header_over_several_batches() {
    let rows = result(BATCH_ROWS * 2 + 5);

    let (text, progress) = exported("md-batches", Format::Markdown, rows.clone()).await;

    assert_eq!(text, to_markdown(&columns(), &rows));
    assert!(text.starts_with("| id | Note |\n| --- | --- |\n| 0 |  |\n| 1 |  |\n"));
    assert!(text.contains("| 2 | it's a\\|b |\n| 3 | one<br>two |\n"));
    assert_eq!(progress, [1_000, 2_000, 2_005]);
}

#[tokio::test]
async fn insert_writes_every_row_of_several_batches() {
    let rows = result(BATCH_ROWS * 2 + 5);

    let (text, progress) = exported("sql-batches", INSERT, rows.clone()).await;

    assert_eq!(text, to_insert(Engine::Postgres, None, &columns(), &rows));
    assert!(text.starts_with(
        "insert into my_table (id, \"Note\") values ('0', null);\n\
         insert into my_table (id, \"Note\") values ('1', '');\n\
         insert into my_table (id, \"Note\") values ('2', 'it''s a|b');\n"
    ));
    assert_eq!(progress, [1_000, 2_000, 2_005]);
}

#[tokio::test]
async fn insert_writes_into_the_table_it_is_given() {
    let path = file("sql-table");

    export_table(
        &mut session(result(1)),
        "select",
        Some(&Table {
            name: "s.\"My Table\"",
            key: &[],
            columns: 2,
        }),
        Output::File(&path),
        options(INSERT),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .await
    .expect("the export succeeds");

    assert_eq!(
        std::fs::read_to_string(&path).expect("the file is read"),
        "insert into s.\"My Table\" (id, \"Note\") values ('0', null);\n"
    );
    std::fs::remove_file(path).expect("the file is removed");
}

#[tokio::test]
async fn an_empty_result_keeps_only_the_markdown_header() {
    let (markdown, _) = exported("md-empty", Format::Markdown, Vec::new()).await;
    let (insert, _) = exported("sql-empty", INSERT, Vec::new()).await;

    assert_eq!(markdown, "| id | Note |\n| --- | --- |\n");
    assert_eq!(insert, "");
}

#[tokio::test]
async fn a_cancelled_export_stops_the_server_and_removes_its_file() {
    for (name, format) in [
        ("md", Format::Markdown),
        ("insert", INSERT),
        ("update", UPDATE),
        ("where", WHERE),
    ] {
        let path = file(&format!("cancel-{name}"));
        let mut session = session(result(BATCH_ROWS * 3));
        let cancel = AtomicBool::new(false);
        let mut progress = Vec::new();

        let written = export_table(
            &mut session,
            "select",
            Some(&keyed(&key())),
            Output::File(&path),
            options(format),
            &cancel,
            &mut |total| {
                progress.push(total);
                cancel.store(true, Ordering::Relaxed);
            },
        )
        .await;

        assert!(matches!(written, Err(CoreError::ExportCancelled)));
        assert_eq!(progress, [1_000]);
        assert!(session.cancelled.0.load(Ordering::Relaxed));
        assert!(!path.exists());
    }
}

fn key() -> Vec<String> {
    vec!["id".to_owned()]
}

fn keyed(key: &[String]) -> Table<'_> {
    Table {
        name: "s.t",
        key,
        columns: 2,
    }
}

#[tokio::test]
async fn update_writes_one_statement_per_row_over_several_batches() {
    let count = BATCH_ROWS * 2 + 5;
    let path = file("update-batches");
    let key = key();
    let mut progress = Vec::new();

    export_table(
        &mut session(result(count)),
        "select",
        Some(&keyed(&key)),
        Output::File(&path),
        options(UPDATE),
        &AtomicBool::new(false),
        &mut |total| progress.push(total),
    )
    .await
    .expect("the export succeeds");

    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");
    let held = to_update(
        Engine::Postgres,
        Some(("s", "t")),
        &key,
        &columns(),
        &result(count),
    );
    assert_eq!(text, held.expect("the table has a key"));
    assert!(text.starts_with(
        "update s.t set \"Note\" = null where id = '0';\n\
         update s.t set \"Note\" = '' where id = '1';\n\
         update s.t set \"Note\" = 'it''s a|b' where id = '2';\n"
    ));
    assert_eq!(progress, [1_000, 2_000, 2_005]);
}

#[tokio::test]
async fn where_joins_every_row_with_or_across_batches() {
    let rows = result(BATCH_ROWS * 2 + 5);

    let (text, _) = exported("where-batches", WHERE, rows.clone()).await;

    // `to_text` writes the rows as one batch.
    assert_eq!(text, to_text(&columns(), &rows, options(WHERE)));
    assert!(text.starts_with("id = '0' and \"Note\" is null\nor id = '1' and \"Note\" = ''\n"));
    assert!(text.contains("\nor id = '1000' and \"Note\" is null\nor id = '1001'"));
    assert!(text.ends_with("or id = '2004' and \"Note\" = 'ñandú 😀'\n"));
}

#[tokio::test]
async fn an_empty_result_writes_no_condition_and_no_update() {
    let (clause, _) = exported("where-empty", WHERE, Vec::new()).await;
    let path = file("update-empty");

    export_table(
        &mut session(Vec::new()),
        "select",
        Some(&keyed(&key())),
        Output::File(&path),
        options(UPDATE),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .await
    .expect("the export succeeds");

    assert_eq!(clause, "");
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file is read"),
        ""
    );
    std::fs::remove_file(path).expect("the file is removed");
}

#[tokio::test]
async fn update_is_refused_before_the_query_is_sent_or_the_file_touched() {
    let path = file("update-refused");
    std::fs::write(&path, "kept").expect("the file is written");
    let (none, all) = (Vec::new(), ["id", "Note"].map(str::to_owned));

    // No table, a table without a primary key and one that is all key.
    for table in [None, Some(keyed(&none)), Some(keyed(&all))] {
        let mut session = session(result(1));

        let written = export_table(
            &mut session,
            "select",
            table.as_ref(),
            Output::File(&path),
            options(UPDATE),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .await;

        assert!(matches!(written, Err(CoreError::NoUpdateKey)));
        assert!(session.sent.is_empty());
    }
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file is read"),
        "kept"
    );
    std::fs::remove_file(path).expect("the file is removed");
}

#[tokio::test]
async fn a_text_is_the_file_until_it_does_not_fit() {
    let rows = result(BATCH_ROWS + 5);
    let expected = to_text(&columns(), &rows, options(Format::Csv));

    for (room, fits) in [(expected.len(), true), (expected.len() - 1, false)] {
        let mut session = session(rows.clone());
        let mut text = LimitedText::new(room);
        let written = export_table(
            &mut session,
            "select",
            None,
            Output::Text(&mut text),
            options(Format::Csv),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .await;

        // One cut short leaves nothing for the server to send.
        assert_eq!(session.cancelled.0.load(Ordering::Relaxed), !fits);
        match written {
            Ok(count) => {
                assert!(fits);
                assert_eq!(count, rows.len() as u64);
                assert_eq!(text.into_string(), expected);
            }
            Err(error) => assert!(!fits && matches!(error, CoreError::TooLargeToCopy(_))),
        }
    }
}
