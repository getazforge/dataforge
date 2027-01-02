//! A table copied from one engine to another, and compared with its source. Each test runs
//! when the ports of both servers are set; see the engine's modules for the variables.

use std::sync::atomic::AtomicBool;

use df_core::compare::data::compare_tables;
use df_core::transfer::{ColumnMap, CopyMode, CopyPlan, TableId, copy_table};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode};

use crate::mssql::support as mssql;
use crate::mysql::support::{self as mysql, DropOnExit};
use crate::mysql::turn::shared_turn;
use crate::postgres::copy::Source;

/// The mapping that copies every column under its own name.
pub(crate) fn same_names(columns: &[&str]) -> Vec<ColumnMap> {
    let map = |name: &&str| ColumnMap {
        from: (*name).to_owned(),
        to: (*name).to_owned(),
    };
    columns.iter().map(map).collect()
}

/// Copies `source` to a new table of `target`, then finds no difference between them.
async fn round_trip(
    source: (&mut dyn Session, Engine, &TableId),
    target: (&mut dyn Session, Engine, &TableId),
    columns: &[&str],
) {
    let (from, from_engine, from_table) = source;
    let (to, to_engine, to_table) = target;
    let plan = CopyPlan {
        source: from_table.clone(),
        target: to_table.clone(),
        same_database: false,
        columns: same_names(columns),
        mode: CopyMode::Create,
    };
    let cancel = AtomicBool::new(false);
    let copied = copy_table(
        (&mut *from, from_engine),
        (&mut *to, to_engine),
        &plan,
        &cancel,
        &mut |_| {},
    )
    .await
    .expect("copies");
    assert_eq!(copied, 3);

    let diff = compare_tables(
        (from, from_engine, from_table),
        (to, to_engine, to_table),
        &["id".to_owned()],
        &cancel,
    )
    .await
    .expect("compares");
    assert_eq!(diff.rows, [], "{to_engine}");
    assert_eq!(diff.unchanged, 3);
}

fn table(schema: &str, table: &str) -> TableId {
    TableId {
        schema: schema.to_owned(),
        table: table.to_owned(),
    }
}

/// From PostgreSQL to the MySQL family and back.
async fn to_mysql_and_back(engine: Engine, id: &str) {
    let Some(mut source) = Source::create(id).await else {
        return;
    };
    let Some((config, password)) = mysql::server_of(engine, false) else {
        return;
    };
    let _turn = shared_turn().await;
    let name = format!("df_it_copy_{id}_{}", std::process::id());
    let _cleanup = DropOnExit::on(engine, [format!("table {name}")]);
    let mut target = df_driver_mysql::connect(&config, Some(&password))
        .await
        .expect("connects");
    let there = table(&config.database, &name);
    round_trip(
        (&mut *source.session, Engine::Postgres, &source.table),
        (&mut target, engine, &there),
        Source::COLUMNS,
    )
    .await;
    let back = table(&source.table.schema, "back");
    round_trip(
        (&mut target, engine, &there),
        (&mut *source.session, Engine::Postgres, &back),
        Source::COLUMNS,
    )
    .await;
}

#[tokio::test]
async fn a_table_reaches_mysql_and_returns_unchanged() {
    to_mysql_and_back(Engine::MySql, "mysql").await;
}

#[tokio::test]
async fn a_table_reaches_mariadb_and_returns_unchanged() {
    to_mysql_and_back(Engine::MariaDb, "mariadb").await;
}

#[tokio::test]
async fn a_table_reaches_sql_server_and_returns_unchanged() {
    let Some(mut source) = Source::create("mssql").await else {
        return;
    };
    let Some(mut target) = mssql::session().await else {
        return;
    };
    let _turn = mssql::catalog_turn().await;
    let name = format!("df_it_copy_{}", std::process::id());
    let _cleanup = mssql::DropOnExit::new([format!("table dbo.{name}")]);
    let there = table("dbo", &name);
    round_trip(
        (&mut *source.session, Engine::Postgres, &source.table),
        (&mut target, Engine::SqlServer, &there),
        Source::COLUMNS,
    )
    .await;
    let back = table(&source.table.schema, "back");
    round_trip(
        (&mut target, Engine::SqlServer, &there),
        (&mut *source.session, Engine::Postgres, &back),
        Source::COLUMNS,
    )
    .await;
}

#[tokio::test]
async fn a_table_reaches_sqlite_and_returns_unchanged() {
    let Some(mut source) = Source::create("sqlite").await else {
        return;
    };
    let file = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("copy-{}.db", std::process::id()));
    std::fs::write(&file, []).expect("a new file");
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Sqlite,
        host: String::new(),
        host_addr: None,
        port: 0,
        database: file.to_string_lossy().into_owned(),
        user: None,
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Default::default(),
        trusted_certificate: None,
    };
    let mut target = df_driver_sqlite::connect(&config).await.expect("opens");
    let there = table("main", "copied");
    round_trip(
        (&mut *source.session, Engine::Postgres, &source.table),
        (&mut target, Engine::Sqlite, &there),
        Source::COLUMNS,
    )
    .await;
    let back = table(&source.table.schema, "back");
    round_trip(
        (&mut target, Engine::Sqlite, &there),
        (&mut *source.session, Engine::Postgres, &back),
        Source::COLUMNS,
    )
    .await;
    std::fs::remove_file(&file).expect("removes");
}
