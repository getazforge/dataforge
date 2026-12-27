//! Exports to a file through a session that streams a scripted result.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Engine, Row};

use super::*;
use crate::test_session::Scripted;

const INSERT: Format = Format::Insert(Engine::Postgres);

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

    table_to_file(
        &mut session(result(1)),
        "select",
        "s.\"My Table\"",
        &path,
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
    for format in [Format::Markdown, INSERT] {
        let path = file(&format!("cancel-{}", format.extension()));
        let mut session = session(result(BATCH_ROWS * 3));
        let cancel = AtomicBool::new(false);
        let mut progress = Vec::new();

        let written = to_file(
            &mut session,
            "select",
            &path,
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
