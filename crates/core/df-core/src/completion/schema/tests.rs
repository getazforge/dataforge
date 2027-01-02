use df_driver_api::{ColumnInfo, Engine, SchemaObjects, TableDetails, TableEntry};

use crate::Explorer;
use crate::completion::{Suggestion, SuggestionKind, complete};
use crate::test_session::Scripted;

/// An explorer of the schemas `a`, `b` and `Mixed Case`, each with the same objects,
/// where any table has the column `id`.
fn explorer() -> Explorer {
    explorer_of("Mixed Case", &["id"])
}

/// [`explorer`] with `third` for its third schema and `columns` in every table.
fn explorer_of(third: &str, columns: &[&str]) -> Explorer {
    let table = |name: &str| TableEntry {
        name: name.to_owned(),
        ..TableEntry::default()
    };
    Explorer::new(Box::new(Scripted {
        more_schemas: vec![third.to_owned()],
        objects: SchemaObjects {
            tables: vec![table("orders"), table("Order Lines")],
            views: vec!["totals".to_owned()],
            materialized_views: vec!["daily".to_owned()],
            ..SchemaObjects::default()
        },
        details: Some(TableDetails {
            columns: columns
                .iter()
                .map(|&name| ColumnInfo {
                    name: name.to_owned(),
                    type_name: "integer".to_owned(),
                    nullable: false,
                    enum_labels: Vec::new(),
                })
                .collect(),
            ..TableDetails::default()
        }),
        ..Scripted::default()
    }))
}

/// Completes at the `|` of `marked`, on PostgreSQL.
async fn at(
    marked: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Vec<Suggestion> {
    at_on(Engine::Postgres, marked, current_schema, explorer).await
}

async fn at_on(
    engine: Engine,
    marked: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Vec<Suggestion> {
    let caret = marked.find('|').expect("every case marks its caret");
    let text = marked.replacen('|', "", 1);
    complete(engine, &text, caret, current_schema, explorer)
        .await
        .expect("completes")
}

fn inserts(suggestions: &[Suggestion]) -> Vec<&str> {
    suggestions.iter().map(|s| s.insert.as_str()).collect()
}

const OBJECTS: [&str; 4] = ["orders", "\"Order Lines\"", "totals", "daily"];

#[tokio::test]
async fn lists_a_schemas_tables_then_views_then_materialized_views() {
    let offered = at("select * from a.|", None, &mut explorer()).await;
    assert_eq!(inserts(&offered), OBJECTS);
    let kinds: Vec<_> = offered.into_iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        [
            SuggestionKind::Table,
            SuggestionKind::Table,
            SuggestionKind::View,
            SuggestionKind::MaterializedView,
        ]
    );
}

#[tokio::test]
async fn reaches_the_schema_wherever_its_name_is_typed() {
    let cases = [
        "select * from a.|",
        "select * from a.| where true",
        "select * from b.t join a.|",
        "select a.|",
        "select a.| from b.t",
        "select * from b.t where a.|",
        "insert into a.|",
        "update a.|",
        // Unquoted words fold to lower case, quoted ones are exact.
        "select * from A.|",
        "select * from \"a\".|",
        "select * from \"Mixed Case\".|",
    ];
    for marked in cases {
        for current in [None, Some("b")] {
            let offered = at(marked, current, &mut explorer()).await;
            assert_eq!(inserts(&offered), OBJECTS, "{marked} {current:?}");
        }
    }
}

#[tokio::test]
async fn an_alias_or_table_of_the_statement_wins_over_a_schema() {
    let cases = [
        ("select a.| from b.t a", None),
        ("select A.| from b.t \"a\"", None),
        ("select a.| from b.a", None),
        ("select a.| from a", Some("b")),
    ];
    for (marked, current) in cases {
        // The current schema has no table `a`, so the last case resolves to nothing.
        let expected: &[&str] = if current.is_some() { &[] } else { &["id"] };
        let offered = at(marked, current, &mut explorer()).await;
        assert_eq!(inserts(&offered), expected, "{marked}");
    }
    // Without a current schema the table's own is unknown, yet its name is taken.
    assert_eq!(at("select a.| from a", None, &mut explorer()).await, []);
}

#[tokio::test]
async fn a_word_that_names_nothing_asks_for_no_schemas_objects() {
    let mut explorer = explorer();
    for marked in [
        "select * from z.|",
        "select z.|",
        "select * from \"A\".|",
        "select * from mixed.|",
    ] {
        assert_eq!(at(marked, None, &mut explorer).await, [], "{marked}");
    }
    assert_eq!(explorer.take_sent(), ["list schemas"]);
}

#[tokio::test]
async fn each_engine_reads_and_writes_names_by_its_own_rules() {
    let mysql = ["orders", "`Order Lines`", "totals", "daily"];
    let mssql = ["orders", "[Order Lines]", "totals", "daily"];
    let engines = [
        (Engine::MySql, "`Mixed Case`", mysql, "id"),
        (Engine::MariaDb, "`mixed case`", mysql, "id"),
        (Engine::SqlServer, "[MIXED CASE]", mssql, "id"),
    ];
    for (engine, schema, objects, column) in engines {
        let mut explorer = explorer();
        let marked = format!("select * from {schema}.|");
        let offered = at_on(engine, &marked, None, &mut explorer).await;
        assert_eq!(inserts(&offered), objects, "{engine} {marked}");

        let marked = format!("select O.| from {schema}.Orders o");
        let offered = at_on(engine, &marked, None, &mut explorer).await;
        assert_eq!(inserts(&offered), [column], "{engine} {marked}");
        assert_eq!(offered[0].name, "id");

        // The schema was found under its own name, not listed again under the one typed.
        assert_eq!(
            explorer.take_sent(),
            ["list schemas", "list Mixed Case"],
            "{engine}"
        );

        let offered = at_on(engine, "select * from |", None, &mut explorer).await;
        assert_eq!(offered.len(), 6, "{engine}");
        assert_eq!(
            offered[5].insert,
            format!("{}.{}", quoted(engine), objects[1])
        );
    }
    for engine in [Engine::MongoDb, Engine::Redis] {
        assert_eq!(at_on(engine, "select a.|", None, &mut explorer()).await, []);
    }
}

#[tokio::test]
async fn mysql_and_mariadb_leave_the_sessions_database_out() {
    // As the profile may spell the database, in another case than the server.
    for (engine, current) in [(Engine::MySql, "b"), (Engine::MariaDb, "B")] {
        let mut explorer = explorer();
        let offered = at_on(engine, "select * from |", Some(current), &mut explorer).await;
        assert_eq!(
            inserts(&offered),
            [
                "orders",
                "`Order Lines`",
                "a.orders",
                "a.`Order Lines`",
                "`Mixed Case`.orders",
                "`Mixed Case`.`Order Lines`",
            ],
            "{engine}"
        );
        // The statement's own `with` takes the bare name.
        let marked = "with orders as (select 1) select * from |";
        let offered = at_on(engine, marked, Some(current), &mut explorer).await;
        assert_eq!(inserts(&offered)[..2], ["b.orders", "`Order Lines`"]);

        let offered = at_on(
            engine,
            "select o.| from orders o",
            Some(current),
            &mut explorer,
        )
        .await;
        assert_eq!(inserts(&offered), ["id"], "{engine}");
        let marked = "select * from a.orders join |";
        let offered = at_on(engine, marked, Some(current), &mut explorer).await;
        assert_eq!(inserts(&offered)[..2], ["orders", "`Order Lines`"]);
    }
    // PostgreSQL and SQL Server keep the schema.
    for (engine, expected) in [
        (Engine::Postgres, "b.orders"),
        (Engine::SqlServer, "b.orders"),
    ] {
        let offered = at_on(engine, "select * from |", Some("b"), &mut explorer()).await;
        assert_eq!(offered[0].insert, expected, "{engine}");
    }
}

/// `main` is the session's own database, `a` and `b` stand for attached ones.
#[tokio::test]
async fn sqlite_offers_columns_and_tables() {
    let mut explorer = explorer_of("main", &["id", "index"]);
    let columns = ["id", "\"index\""];
    for marked in [
        "select | from orders",
        "select * from orders where |",
        "select * from orders order by |",
        "select o.| from orders o",
        "select o.| from Orders o",
        "select l.| from \"Order Lines\" l",
        "select o.| from a.orders o",
    ] {
        let offered = at_on(Engine::Sqlite, marked, Some("main"), &mut explorer).await;
        assert_eq!(inserts(&offered), columns, "{marked}");
    }
    let tables = [
        "orders",
        "\"Order Lines\"",
        "a.orders",
        "a.\"Order Lines\"",
        "b.orders",
        "b.\"Order Lines\"",
    ];
    let offered = at_on(
        Engine::Sqlite,
        "select * from |",
        Some("main"),
        &mut explorer,
    )
    .await;
    assert_eq!(inserts(&offered), tables);
    for marked in ["insert into |", "update |"] {
        let offered = at_on(Engine::Sqlite, marked, Some("main"), &mut explorer).await;
        assert_eq!(
            inserts(&offered)[..3],
            ["orders", "\"Order Lines\"", "totals"],
            "{marked}"
        );
    }
    let offered = at_on(Engine::Sqlite, "call |", Some("main"), &mut explorer).await;
    assert_eq!(offered, []);
}

fn quoted(engine: Engine) -> &'static str {
    match engine {
        Engine::SqlServer => "[Mixed Case]",
        _ => "`Mixed Case`",
    }
}
