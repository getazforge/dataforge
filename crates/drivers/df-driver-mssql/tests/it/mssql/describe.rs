//! `describe_table` against a real server; see `mssql.rs` for the variables. Each test
//! creates the tables it reads, named after its process, and drops them.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use df_driver_api::{ColumnInfo, ForeignKey, IndexInfo, KeyInfo, Session, TableDetails};
use df_driver_mssql::MssqlSession;
use support::{DropOnExit, catalog_turn, run, session};

fn name(suffix: &str) -> String {
    format!("df_desc_{}_{suffix}", std::process::id())
}

async fn describe(session: &mut MssqlSession, table: &str) -> TableDetails {
    session.describe_table("dbo", table).await.expect("reads")
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}

#[tokio::test]
async fn describes_columns_keys_foreign_keys_and_indexes() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (parent, child) = (name("parent"), name("child"));
    let _cleanup = DropOnExit::new([format!("table dbo.{child}"), format!("table dbo.{parent}")]);
    run(
        &mut s,
        &format!("create table dbo.{parent} (a int, b int, primary key (a, b))"),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create table dbo.{child} (\
             id int identity constraint {child}_pk primary key, \
             [a]]b] nvarchar(20) null, \
             hidden varchar(10) masked with (function = 'default()') null, \
             pa int not null, pb int not null, \
             constraint {child}_uq unique (pb, pa), \
             constraint {child}_fk foreign key (pa, pb) references dbo.{parent} (a, b))"
        ),
    )
    .await;
    run(
        &mut s,
        &format!("create index {child}_ix on dbo.{child} (pa)"),
    )
    .await;

    let found = describe(&mut s, &child).await;

    let column = |name: &str, type_name: &str, nullable| ColumnInfo {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        nullable,
        enum_labels: Vec::new(),
    };
    assert_eq!(
        found.columns,
        [
            column("id", "int", false),
            column("a]b", "nvarchar(20)", true),
            column("hidden", "varchar(10)", true),
            column("pa", "int", false),
            column("pb", "int", false),
        ]
    );
    let key = |suffix: &str, columns: &[&str], primary| KeyInfo {
        name: format!("{child}_{suffix}"),
        columns: owned(columns),
        primary,
    };
    assert_eq!(
        found.keys,
        [key("pk", &["id"], true), key("uq", &["pb", "pa"], false)]
    );
    assert_eq!(
        found.foreign_keys,
        [ForeignKey {
            name: format!("{child}_fk"),
            columns: owned(&["pa", "pb"]),
            referenced_schema: "dbo".to_owned(),
            referenced_table: parent,
            referenced_columns: owned(&["a", "b"]),
        }]
    );
    let index = |suffix: &str, unique| IndexInfo {
        name: format!("{child}_{suffix}"),
        unique,
    };
    assert_eq!(
        found.indexes,
        [index("ix", false), index("pk", true), index("uq", true)]
    );
    assert_eq!(found.row_locator.as_deref(), Some("%%physloc%%"));
}

#[tokio::test]
async fn only_an_ordinary_table_has_a_row_locator() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (heap, view) = (name("heap"), name("view"));
    let _cleanup = DropOnExit::new([format!("view dbo.{view}"), format!("table dbo.{heap}")]);
    run(&mut s, &format!("create table dbo.{heap} (a int)")).await;
    run(
        &mut s,
        &format!("create view dbo.{view} as select a from dbo.{heap}"),
    )
    .await;

    let table = describe(&mut s, &heap).await;
    assert_eq!(table.keys, []);
    assert_eq!(table.row_locator.as_deref(), Some("%%physloc%%"));
    let view = describe(&mut s, &view).await;
    assert_eq!(view.columns.len(), 1);
    assert_eq!(view.row_locator, None);
    assert_eq!(
        describe(&mut s, &name("absent")).await,
        TableDetails::default()
    );
}
