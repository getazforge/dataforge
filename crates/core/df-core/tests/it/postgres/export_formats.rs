//! SQL, Markdown and XLSX exports from a real server. Runs when `DF_TEST_PG_PORT` is
//! set; see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use df_core::export::{ExportOptions, to_file};
use df_core::{CoreError, Format, TableGrid};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_postgres::connect;

use crate::xlsx;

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
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect(&config, Some(&password)).await.expect("connects");
    Some(Box::new(session))
}

async fn run(session: &mut dyn Session, sql: &str) -> ExecOutcome {
    session.execute(sql, 1).await.expect(sql)
}

fn file(format: &Format) -> PathBuf {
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
    let path = file(&format);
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
    let path = file(&Format::Markdown);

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

#[tokio::test]
async fn the_update_and_where_files_restore_and_find_the_rows_of_a_table() {
    let (Some(mut session), Some(tab), Some(other)) =
        (session().await, session().await, session().await)
    else {
        return;
    };
    let schema = format!("df_export_keyed_{}", std::process::id());
    run(session.as_mut(), &format!("create schema {schema}")).await;
    let table = format!("{schema}.scratch");
    let create = format!("create table {table} as select *, id % 7 as part from ({SERIES}) s");
    run(session.as_mut(), &create).await;
    let key = format!("alter table {table} add primary key (part, id)");
    run(session.as_mut(), &key).await;
    run(
        session.as_mut(),
        &format!("create table {schema}.loose (id int)"),
    )
    .await;
    let digest = format!("select md5(string_agg(t::text, ',' order by id)) from {table} t");
    let before = run(session.as_mut(), &digest).await;

    let cancel = AtomicBool::new(false);
    let format = Format::Update(Engine::Postgres);
    let path = file(&format);
    let mut grid = TableGrid::open(tab, Engine::Postgres, &schema, "scratch", 10)
        .await
        .expect("opens");
    grid.export(&path, options(format), &cancel, &mut |_| {})
        .await
        .expect("exports the updates");
    let updates = std::fs::read_to_string(&path).expect("the file is read");
    let format = Format::Where(Engine::Postgres);
    grid.export(&path, options(format), &cancel, &mut |_| {})
        .await
        .expect("exports the clause");
    let clause = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(&path).expect("the file is removed");

    let mut loose = TableGrid::open(other, Engine::Postgres, &schema, "loose", 10)
        .await
        .expect("opens");
    loose.take_sent();
    let format = Format::Update(Engine::Postgres);
    let refused = loose
        .export(&path, options(format), &cancel, &mut |_| {})
        .await;
    let sent = loose.take_sent();
    drop((grid, loose));

    let change = format!("update {table} set \"Note\" = 'changed'");
    run(session.as_mut(), &change).await;
    run(session.as_mut(), "begin").await;
    for statement in df_sql::split(&updates) {
        run(session.as_mut(), statement.text).await;
    }
    run(session.as_mut(), "commit").await;
    let after = run(session.as_mut(), &digest).await;
    let count = format!("select count(*) from {table} where {clause}");
    let found = run(session.as_mut(), &count).await;
    run(session.as_mut(), &format!("drop schema {schema} cascade")).await;

    let (ExecOutcome::Rows(before), ExecOutcome::Rows(after), ExecOutcome::Rows(found)) =
        (before, after, found)
    else {
        panic!("the queries return rows");
    };
    assert_eq!(after.rows, before.rows);
    assert_eq!(found.rows, [[Some(ROWS.to_string())]]);
    assert!(matches!(refused, Err(CoreError::NoUpdateKey)));
    assert!(sent.is_empty(), "{sent:?}");
    assert!(!path.exists());
}

#[tokio::test]
async fn a_table_exports_to_a_sheet_with_its_types() {
    let (Some(mut session), Some(mut tab)) = (session().await, session().await) else {
        return;
    };
    let schema = format!("df_export_xlsx_{}", std::process::id());
    run(session.as_mut(), &format!("create schema {schema}")).await;
    let create = format!(
        "create table {schema}.\"My/Table\" (n int, big int8, price numeric(10,2), \
             ratio float8, ok bool, day date, at time, made timestamp, seen timestamptz, note text);\
         insert into {schema}.\"My/Table\" values \
             (1, 9007199254740993, 12.50, 0.1, true, '2024-05-06', '18:00', \
              '2024-05-06 06:00:00.25', '2024-05-06 06:00:00+00', '=1+1'), \
             (2, 42, null, 'NaN', false, '1815-12-10', null, null, null, '')"
    );
    for statement in create.split(';') {
        run(session.as_mut(), statement).await;
    }
    run(tab.as_mut(), "set time zone 'UTC'").await;

    let format = Format::Xlsx(Engine::Postgres);
    let path = file(&format);
    let mut grid = TableGrid::open(tab, Engine::Postgres, &schema, "My/Table", 10)
        .await
        .expect("opens");
    let never = AtomicBool::new(false);
    let written = grid
        .export(&path, options(format), &never, &mut |_| {})
        .await;
    drop(grid);
    run(session.as_mut(), &format!("drop schema {schema} cascade")).await;
    assert_eq!(written.expect("exports"), 2);
    let (name, cells) = xlsx::read(&path);
    std::fs::remove_file(path).expect("the file is removed");

    assert_eq!(name, "My_Table");
    assert_eq!(
        cells[1],
        [
            "1",
            r#""9007199254740993""#,
            "12.5",
            "0.1",
            "true",
            "45418|yyyy-mm-dd",
            "0.75|hh:mm:ss",
            "45418.25000289352|yyyy-mm-dd hh:mm:ss.000",
            r#"45418.25|yyyy-mm-dd hh:mm:ss"+00""#,
            r#""=1+1""#,
        ]
    );
    let second = ["2", "42", "", r#""NaN""#, "false", r#""1815-12-10""#];
    assert_eq!(cells[2], second);
}
