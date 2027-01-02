//! Completion on a real SQLite file, with another database attached.

use std::fs;

use df_core::completion::complete;
use df_core::{Explorer, home_schema};
use df_driver_api::Session;
use df_driver_sqlite::connect;

use super::Database;

#[tokio::test]
async fn completes_names_of_the_file_and_of_an_attached_database() {
    let db = Database::create(
        "completion",
        &[
            r#"create table "Order Lines" (id integer primary key, "index" text)"#,
            r#"create table notes (line integer references "Order Lines")"#,
            "create view totals as select id from \"Order Lines\"",
        ],
    )
    .await;
    let mut session = connect(&db.config).await.unwrap();
    let other = db.dir.join("other.db");
    // SQLite attaches an empty file as an empty database.
    fs::write(&other, []).unwrap();
    let attach = format!("attach '{}' as other", other.display());
    for statement in [&attach, "create table other.archive (old integer)"] {
        session.execute(statement, 100).await.unwrap();
    }
    let mut explorer = Explorer::new(Box::new(session));
    let current = home_schema(&db.config);

    // (text with the caret at `|`, what is inserted)
    let cases: [(&str, &[&str]); 6] = [
        (
            "update |",
            &["\"Order Lines\"", "notes", "totals", "other.archive"],
        ),
        (r#"select | from "Order Lines""#, &["id", "\"index\""]),
        (r#"select l.| from "order lines" l"#, &["id", "\"index\""]),
        ("select * from other.|", &["archive"]),
        (
            "select * from notes join |",
            &[r#""Order Lines" o on notes.line = o.id"#, "notes"],
        ),
        ("select a.| from other.archive a", &["old"]),
    ];
    for (marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let text = marked.replacen('|', "", 1);
        let offered = complete(
            db.config.engine,
            &text,
            caret,
            current.as_deref(),
            &mut explorer,
        )
        .await
        .unwrap();
        let inserted: Vec<_> = offered.iter().map(|s| s.insert.as_str()).collect();
        assert_eq!(inserted, expected, "{marked}");
    }
    drop(explorer);
    db.remove();
}
