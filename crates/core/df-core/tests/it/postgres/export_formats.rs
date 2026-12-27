//! SQL INSERT and Markdown exports from a real server. Runs when `DF_TEST_PG_PORT` is
//! set; see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use df_core::export::{ExportOptions, to_file};
use df_core::{Format, TableGrid};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_postgres::connect;

const ROWS: u64 = 3_000;
/// NULLs, and notes with a quote, a `|`, a backslash and a line break.
const SERIES: &str = "select n as id, case n % 3 when 0 then null when 1 then '' \
    else E'it''s a|b \\\\ and\\nñandú ' || n end as \"Note\" from generate_series(1, 3000) n";

async fn session() -> Option<Box<dyn Session>> {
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
        read_only: false,
        ssl_mode: SslMode::Disable,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect(&config, Some(&password)).await.expect("connects");
    Some(Box::new(session))
}

async fn run(session: &mut dyn Session, sql: &str) -> ExecOutcome {
    session.execute(sql, 1).await.expect(sql)
}

fn file(format: Format) -> PathBuf {
    let name = format!("df-export-live-{}", std::process::id());
    std::env::temp_dir()
        .join(name)
        .with_extension(format.extension())
}

fn options(format: Format) -> ExportOptions {
    ExportOptions {
        format,
        header: true,
    }
}

#[tokio::test]
async fn the_insert_file_of_a_table_loads_the_same_rows_back() {
    let (Some(mut session), Some(tab)) = (session().await, session().await) else {
        return;
    };
    let schema = format!("df_export_{}", std::process::id());
    run(session.as_mut(), &format!("create schema {schema}")).await;
    let table = format!("{schema}.scratch");
    let create = format!("create table {table} as {SERIES}");
    run(session.as_mut(), &create).await;
    // A row's values as text, so that one comparison covers the whole table.
    let digest = format!("select md5(string_agg(t::text, ',' order by id)) from {table} t");
    let before = run(session.as_mut(), &digest).await;

    let format = Format::Insert(Engine::Postgres);
    let path = file(format);
    let mut grid = TableGrid::open(tab, Engine::Postgres, &schema, "scratch", 10)
        .await
        .expect("opens");
    let cancel = AtomicBool::new(false);
    let written = grid
        .export(&path, options(format), &cancel, &mut |_| {})
        .await
        .expect("exports");
    let script = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");
    drop(grid);

    run(session.as_mut(), &format!("truncate {table}")).await;
    let statements = df_sql::split(&script);
    // One transaction: a commit per row would wait for the disk three thousand times.
    run(session.as_mut(), "begin").await;
    for statement in &statements {
        run(session.as_mut(), statement.text).await;
    }
    run(session.as_mut(), "commit").await;
    let after = run(session.as_mut(), &digest).await;
    run(session.as_mut(), &format!("drop schema {schema} cascade")).await;

    assert_eq!(written, ROWS);
    assert_eq!(statements.len() as u64, ROWS);
    assert!(script.starts_with(&format!("insert into {table} (id, \"Note\") values (")));
    let (ExecOutcome::Rows(before), ExecOutcome::Rows(after)) = (before, after) else {
        panic!("the digest returns rows");
    };
    assert_eq!(after.rows, before.rows);
}

#[tokio::test]
async fn a_query_exports_to_one_markdown_table() {
    let Some(mut session) = session().await else {
        return;
    };
    let path = file(Format::Markdown);

    let written = to_file(
        session.as_mut(),
        SERIES,
        &path,
        options(Format::Markdown),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .await
    .expect("exports");
    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");

    assert_eq!(written, ROWS);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len() as u64, ROWS + 2);
    assert_eq!(
        lines[..5],
        [
            "| id | Note |",
            "| --- | --- |",
            "| 1 |  |",
            "| 2 | it's a\\|b \\ and<br>ñandú 2 |",
            "| 3 |  |",
        ]
    );
}
