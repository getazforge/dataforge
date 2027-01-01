//! What the explorer reads from a database.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

mod common;

use common::{TestDb, run};
use df_driver_api::{
    ColumnDefault, ForeignKey, IndexInfo, KeyInfo, Param, Session, ViewDefinition,
};
use df_driver_sqlite::SqliteSession;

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
            &[Some(Param::Text(other.to_str().unwrap().to_owned()))],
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
    assert_eq!(details.row_locator.as_deref(), Some("rowid"));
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

/// The row locator `describe_table` reports for `name` after running `ddl`.
async fn locator(session: &mut SqliteSession, ddl: &str, name: &str) -> Option<String> {
    run(session, ddl).await;
    session
        .describe_table("main", name)
        .await
        .unwrap()
        .row_locator
}

#[tokio::test]
async fn a_without_rowid_table_has_no_row_locator() {
    let db = TestDb::new("without-rowid");
    let mut session = db.connect().await;
    let ddl = "create table w (id text primary key) without rowid";
    assert_eq!(locator(&mut session, ddl, "w").await, None);
}

#[tokio::test]
async fn columns_hide_the_rowid_name_by_name() {
    let db = TestDb::new("shadowed");
    let mut session = db.connect().await;
    let one = "create table one (RowID text)";
    assert_eq!(
        locator(&mut session, one, "one").await.as_deref(),
        Some("_rowid_")
    );
    let two = "create table two (rowid, _ROWID_)";
    assert_eq!(
        locator(&mut session, two, "two").await.as_deref(),
        Some("oid")
    );
    let all = "create table three (rowid, _rowid_, oid as (rowid))";
    assert_eq!(locator(&mut session, all, "three").await, None);
}

#[tokio::test]
async fn only_an_ordinary_table_has_a_row_locator() {
    let db = TestDb::new("not-ordinary");
    let mut session = db.connect().await;
    let table = "create table t (a)";
    // Table names are compared without case.
    assert_eq!(
        locator(&mut session, table, "T").await.as_deref(),
        Some("rowid")
    );
    let view = "create view v as select a from t";
    assert_eq!(locator(&mut session, view, "v").await, None);
    let virtual_table = "create virtual table f using fts5(body)";
    assert_eq!(locator(&mut session, virtual_table, "f").await, None);
}

/// The definition of the view `name` of `main`, which the statement `ddl` creates.
async fn created(session: &mut SqliteSession, ddl: &str, name: &str) -> ViewDefinition {
    run(session, ddl).await;
    let view = session.describe_view("main", name).await.unwrap();
    view.unwrap()
}

fn reads(view: &ViewDefinition) -> Vec<&str> {
    assert!(view.reads.iter().all(|(schema, _)| *schema == view.schema));
    let mut names: Vec<&str> = view.reads.iter().map(|(_, name)| name.as_str()).collect();
    names.sort_unstable();
    names
}

#[tokio::test]
async fn describes_a_view_by_its_query_and_columns() {
    let db = TestDb::new("view");
    let mut session = db.connect().await;
    run(&mut session, "create table t (a, b)").await;
    let ddl = "create view if not exists main.[v (as)] /* as */ (x, \"as\") AS\n  \
               select a, 'as;' from T  ;  ";
    let view = created(&mut session, ddl, "V (AS)").await;
    let expected = ViewDefinition {
        schema: "main".to_owned(),
        name: "v (as)".to_owned(),
        materialized: false,
        source: "select a, 'as;' from T".to_owned(),
        comment: None,
        options: names(&["column_list=(x, \"as\")"]),
        reads: vec![("main".to_owned(), "t".to_owned())],
    };
    assert_eq!(view, expected);
    let plain = created(&mut session, "create view p as select (1) as a", "p").await;
    assert_eq!(plain.source, "select (1) as a");
    assert!(plain.options.is_empty() && plain.reads.is_empty());
}

#[tokio::test]
async fn a_view_reads_what_its_query_names_itself() {
    let db = TestDb::new("view-reads");
    let mut session = db.connect().await;
    for table in ["Orders", "customers", "items", "notes"] {
        run(&mut session, &format!("create table {table} (id, name)")).await;
    }
    let cases = [
        (
            "create view joined as select 1 from orders o, `items` join [customers] c on c.id = o.id",
            "joined",
            &["Orders", "customers", "items"][..],
        ),
        // Not the tables the view it reads does.
        (
            "create view nested as select count(*) from joined",
            "nested",
            &["joined"],
        ),
        (
            "create view filtered as select (select max(id) from items) from (select * from notes) \
             where id in (select id from main.customers) and id in orders",
            "filtered",
            &["Orders", "customers", "items", "notes"],
        ),
        // The expression hides the table of its name.
        (
            "create view expressed as with NOTES as (select id from items) \
             select * from notes, json_each('[1]'), sqlite_master",
            "expressed",
            &["items"],
        ),
    ];
    for (ddl, name, expected) in cases {
        let view = created(&mut session, ddl, name).await;
        assert_eq!(reads(&view), expected, "{ddl}");
    }
    run(&mut session, "alter table items rename to \"the items\"").await;
    let view = session.describe_view("main", "joined").await.unwrap();
    assert_eq!(reads(&view.unwrap()), ["Orders", "customers", "the items"]);
}

#[tokio::test]
async fn only_a_lasting_view_has_a_definition() {
    let db = TestDb::new("not-a-view");
    let mut session = db.connect().await;
    run(&mut session, "create table t (a)").await;
    run(&mut session, "create temp view passing as select a from t").await;
    run(&mut session, "attach database ':memory:' as \"the other\"").await;
    run(&mut session, "create table \"the other\".n (a)").await;
    run(
        &mut session,
        "create view \"the other\".v as select a from n",
    )
    .await;
    for (schema, name) in [
        ("main", "t"),
        ("main", "gone"),
        ("main", "v"),
        ("main", "passing"),
        ("temp", "passing"),
    ] {
        let found = session.describe_view(schema, name).await.unwrap();
        assert_eq!(found, None, "{schema}.{name}");
    }
    let view = session.describe_view("the other", "v").await.unwrap();
    assert_eq!(
        view.unwrap().reads,
        [("the other".to_owned(), "n".to_owned())]
    );
}

#[tokio::test]
async fn a_definition_writes_the_keys_defaults_and_indexes() {
    let db = TestDb::new("definition");
    let mut session = db.connect().await;
    for statement in [
        "create table p (id integer primary key)",
        "create table c (a integer not null default 7, \"b c\" text unique,
           p integer references p on delete cascade)",
        "create index by_a on c (a desc) where a > 0",
        "create unique index by_p on c (p)",
        "create index \"by (x)\" on c (lower(\"b c\"), a) -- last",
    ] {
        run(&mut session, statement).await;
    }

    let found = session
        .table_definition("main", "c")
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        found.columns[0].default,
        ColumnDefault::Expression("7".into())
    );
    assert!(found.columns[0].not_null);
    let constraints: Vec<_> = found
        .constraints
        .iter()
        .map(|constraint| constraint.definition.as_str())
        .collect();
    assert_eq!(
        constraints,
        [
            "UNIQUE (\"b c\")",
            "FOREIGN KEY (\"p\") REFERENCES main.p (\"id\") ON DELETE CASCADE",
        ]
    );
    let indexes: Vec<_> = found
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index.unique, index.elements.as_str()))
        .collect();
    assert_eq!(
        indexes,
        [
            ("by (x)", false, "(lower(\"b c\"), a)"),
            ("by_a", false, "(a desc) where a > 0"),
            ("by_p", true, "(\"p\")"),
        ]
    );
    assert_eq!(
        session.table_definition("main", "none").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn only_an_autoincrement_key_is_an_identity() {
    let db = TestDb::new("autoincrement");
    let mut session = db.connect().await;
    for (table, columns, numbered) in [
        ("a", "id integer primary key autoincrement, n int", true),
        ("b", "id integer primary key, n int", false),
        (
            "c",
            "id integer primary key, \"autoincrement\" int /* autoincrement */",
            false,
        ),
    ] {
        run(&mut session, &format!("create table {table} ({columns})")).await;
        let found = session
            .table_definition("main", table)
            .await
            .unwrap()
            .unwrap();
        let expected = match numbered {
            true => ColumnDefault::Identity { always: false },
            false => ColumnDefault::None,
        };
        assert_eq!(found.columns[0].default, expected, "{columns}");
        assert_eq!(found.columns[1].default, ColumnDefault::None, "{columns}");
    }
}

#[tokio::test]
async fn finds_the_foreign_keys_that_point_to_a_table() {
    let db = TestDb::new("referencing");
    let mut session = db.connect().await;
    run(
        &mut session,
        "create table p (a text, b text, primary key (b, a))",
    )
    .await;
    // SQLite takes the name in any case, and no columns for the primary key.
    let ddl = "create table c (id integer primary key, x, y, up references c, \
        foreign key (x, y) references P)";
    run(&mut session, ddl).await;
    let found = session.referencing_keys("main", "p").await.unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((&*found[0].schema, &*found[0].table), ("main", "c"));
    assert_eq!(found[0].key.columns, ["x", "y"]);
    assert_eq!(found[0].key.referenced_columns, ["b", "a"]);
    let own = session.referencing_keys("main", "c").await.unwrap();
    assert_eq!(own[0].key.columns, ["up"]);
}
