//! What the explorer reads from a database.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

mod common;

use common::{TestDb, run};
use df_driver_api::{ForeignKey, IndexInfo, KeyInfo, Session};

fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|&v| v.to_owned()).collect()
}

#[tokio::test]
async fn lists_schemas_tables_and_views() {
    let db = TestDb::new("list");
    let mut session = db.connect().await;
    run(
        &mut session,
        "create table \"Order\" (id integer primary key autoincrement)",
    )
    .await;
    run(
        &mut session,
        "create view recent as select * from \"Order\"",
    )
    .await;
    let other = db.dir.join("other.db");
    std::fs::write(&other, []).unwrap();
    session
        .execute_with_params(
            "attach database ?1 as \"the other\"",
            &[Some(other.to_str().unwrap().to_owned())],
            1,
        )
        .await
        .unwrap();
    run(&mut session, "create table \"the other\".notes (body text)").await;

    assert_eq!(session.list_schemas().await.unwrap(), ["main", "the other"]);
    let main = session.list_schema("main").await.unwrap();
    let tables: Vec<&str> = main.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tables, ["Order"]);
    assert_eq!(main.views, ["recent"]);
    let attached = session.list_schema("the other").await.unwrap();
    assert_eq!(attached.tables[0].name, "notes");
    let notes = session.describe_table("the other", "notes").await.unwrap();
    assert_eq!(notes.columns[0].name, "body");
}

#[tokio::test]
async fn describes_a_table_with_keys_foreign_keys_and_indexes() {
    let db = TestDb::new("describe");
    let mut session = db.connect().await;
    run(
        &mut session,
        "create table customers (id integer primary key)",
    )
    .await;
    run(
        &mut session,
        "create table orders (
           id integer primary key,
           customer_id integer not null references customers (id),
           buyer_id integer references customers,
           code text unique,
           total numeric(10, 2),
           doubled as (total * 2)
         )",
    )
    .await;
    run(
        &mut session,
        "create index orders_customer on orders (customer_id)",
    )
    .await;
    session.take_sent();

    let details = session.describe_table("main", "orders").await.unwrap();
    let columns: Vec<(&str, &str, bool)> = details
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str(), c.nullable))
        .collect();
    assert_eq!(
        columns,
        [
            ("id", "INTEGER", false),
            ("customer_id", "INTEGER", false),
            ("buyer_id", "INTEGER", true),
            ("code", "TEXT", true),
            ("total", "numeric(10, 2)", true),
            ("doubled", "", true),
        ]
    );
    assert_eq!(
        details.keys,
        [
            KeyInfo {
                name: "sqlite_autoindex_orders_1".to_owned(),
                columns: names(&["code"]),
                primary: false,
            },
            KeyInfo {
                name: "primary".to_owned(),
                columns: names(&["id"]),
                primary: true,
            },
        ]
    );
    let to_customers = |id: u32, column: &str| ForeignKey {
        name: format!("orders_fk{id}"),
        columns: names(&[column]),
        referenced_schema: "main".to_owned(),
        referenced_table: "customers".to_owned(),
        referenced_columns: names(&["id"]),
    };
    assert_eq!(
        details.foreign_keys,
        [to_customers(0, "buyer_id"), to_customers(1, "customer_id")]
    );
    assert_eq!(
        details.indexes,
        [
            IndexInfo {
                name: "orders_customer".to_owned(),
                unique: false,
            },
            IndexInfo {
                name: "sqlite_autoindex_orders_1".to_owned(),
                unique: true,
            },
        ]
    );
    assert_eq!(details.row_locator, None);
    assert!(!session.take_sent().is_empty());
}

#[tokio::test]
async fn keeps_a_composite_primary_key_in_key_order() {
    let db = TestDb::new("composite");
    let mut session = db.connect().await;
    run(
        &mut session,
        "create table p (a text, b text, primary key (b, a))",
    )
    .await;
    run(
        &mut session,
        "create table c (x, y, foreign key (x, y) references p)",
    )
    .await;
    let parent = session.describe_table("main", "p").await.unwrap();
    assert_eq!(parent.primary_key().unwrap().columns, ["b", "a"]);
    // Unlike the rowid, these columns accept nulls.
    assert!(parent.columns.iter().all(|c| c.nullable));
    let child = session.describe_table("main", "c").await.unwrap();
    assert_eq!(child.foreign_keys[0].columns, ["x", "y"]);
    assert_eq!(child.foreign_keys[0].referenced_columns, ["b", "a"]);
}
