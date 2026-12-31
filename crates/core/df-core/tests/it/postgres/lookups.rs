//! Documentation, usages, full-text search, long values, and ordering and filtering a table, against
//! a real server.

use std::sync::Arc;

use df_core::documentation::{definition, estimated_rows};
use df_core::grid::RowId;
use df_core::grid::full_text::TextQuery;
use df_core::usages::usages;
use df_core::value_panel::{CHUNK_SIZE, Content, Part};
use df_core::{ObjectKind, ObjectPath, TableGrid, TxMode, ValuePanel};
use df_driver_api::{Engine, Session};

use tokio::task::{LocalSet, spawn_local};

use super::plan_tree::tab;
use super::view_ddl::{run, session};
use crate::{clauses, related};

const ENGINE: Engine = Engine::Postgres;

fn path(schema: &str, kind: ObjectKind, name: &str) -> ObjectPath {
    ObjectPath {
        connection: "shop".into(),
        schema: schema.into(),
        kind,
        name: name.into(),
    }
}

#[tokio::test]
async fn what_uses_an_object_and_what_it_is() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_use_{}", std::process::id());
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.a (id int primary key)",
        "create table {s}.b (a_id int constraint to_a references {s}.a, note text)",
        "create view {s}.v as select id from {s}.a",
        "create function {s}.count_a(lowest int) returns bigint language plpgsql as \
         $$ begin return (select count(*) from {s}.a where id > lowest); end $$",
        "create view {s}.w as select {s}.count_a(1) as n",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let objects = s.list_schema(&schema).await.unwrap();
    let routine = objects.routines[0].clone();
    let listed = [(schema.clone(), Arc::new(objects))];

    let table = path(&schema, ObjectKind::Table, "a");
    let of_table = usages(&mut s, &table, &listed).await;
    let function = path(&schema, ObjectKind::Routine, "count_a");
    let of_function = usages(&mut s, &function, &listed).await;
    let kind = ObjectKind::Routine;
    let source = definition(ENGINE, &mut s, &schema, &kind, "count_a", Some(&routine)).await;
    run(&mut s, &format!("drop schema {schema} cascade")).await;

    let names = |found: Result<df_core::usages::Usages, _>| -> Vec<_> {
        let found = found.expect("reads the catalog");
        assert_eq!(found.unread, []);
        let found = found.found.into_iter();
        found
            .map(|usage| (usage.by.name, usage.foreign_key))
            .collect()
    };
    assert_eq!(
        names(of_table),
        [
            ("b".to_owned(), Some("to_a".to_owned())),
            ("v".to_owned(), None),
            ("count_a".to_owned(), None),
        ]
    );
    assert_eq!(names(of_function), [("w".to_owned(), None)]);
    let source = source.expect("a routine with named arguments has a source");
    assert!(source.contains("lowest integer"), "{source}");
}

#[tokio::test]
async fn a_table_is_about_as_long_as_the_planner_says() {
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    let rows = estimated_rows(ENGINE, &mut tab, "sales", "orders").await;
    assert!(rows.expect("plans").is_some_and(|rows| rows > 0.));
}

#[tokio::test]
async fn a_text_is_found_in_any_column() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_text_{}", std::process::id());
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.t (id int, \"My Note\" text, tags text[], raw bytea)",
        "insert into {s}.t values (100, 'Garden 100%', '{a}', '\\x00'), (2, null, '{garden}', null)",
        "insert into {s}.t select n, 'x', null, null from generate_series(500, 520) n",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let mut found = Vec::new();
    for (text, match_case) in [
        ("garden", false),
        ("garden", true),
        ("0%", true),
        ("5", true),
        ("_", true),
    ] {
        let query = TextQuery {
            text: text.into(),
            match_case,
        };
        found.push(query.search(ENGINE, &mut s, &schema, "t").await);
    }
    run(&mut s, &format!("drop schema {schema} cascade")).await;

    let found: Vec<_> = found
        .into_iter()
        .map(|found| {
            let found = found.expect("searches")?;
            Some((
                found.hits.len(),
                found.hits[0].column.clone(),
                found.has_more,
            ))
        })
        .collect();
    let hits = |rows, column: &str, more| Some((rows, column.to_owned(), more));
    assert_eq!(
        found,
        [
            hits(2, "My Note", false),
            // The array is not written as the server does.
            hits(1, "id", false),
            hits(1, "My Note", false),
            hits(10, "id", true),
            None,
        ]
    );
}

#[tokio::test]
async fn rows_are_ordered_and_filtered_from_the_grid() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_clauses_{}", std::process::id());
    run(&mut s, &format!("create schema {schema}")).await;
    for sql in clauses::script(&format!("{schema}.t"), "\"Full Name\"") {
        run(&mut s, &sql).await;
    }
    let other = session().await.expect("connects again");
    let grid = TableGrid::open(Box::new(other), ENGINE, &schema, "t", 10).await;
    // The schema goes whatever the check finds.
    let checked = tokio::spawn(clauses::check(ENGINE, grid.expect("opens"))).await;
    run(&mut s, &format!("drop schema {schema} cascade")).await;
    checked.expect("the check passes");
}

#[tokio::test]
async fn foreign_keys_are_followed_from_both_ends() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_related_{}", std::process::id());
    run(&mut s, &format!("create schema {schema}")).await;
    let [to, from] = ["\"To\"", "\"From\""].map(|table| format!("{schema}.{table}"));
    for sql in related::script(&to, &from, ("bytea", "'\\x00ff'", "'\\x01'")) {
        run(&mut s, &sql).await;
    }
    let of = schema.clone();
    // The schema goes whatever the check finds.
    let check = async move {
        let open = async || Box::new(session().await.expect("connects")) as Box<dyn Session>;
        related::check(ENGINE, &of, ("To", "From"), open).await;
    };
    let tasks = LocalSet::new();
    let checked = tasks.run_until(async { spawn_local(check).await }).await;
    run(&mut s, &format!("drop schema {schema} cascade")).await;
    checked.expect("the check passes");
}

#[tokio::test]
async fn long_values_are_read_in_parts_on_one_session() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_value_{}", std::process::id());
    let unit = "aé€😀";
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.t (id int, part text, body text, data bytea, primary key (id, part))",
        "insert into {s}.t values (1, 'it''s', repeat('{unit}', 20000), decode(repeat('00ff', 40000), 'hex'))",
    ] {
        let ddl = ddl.replace("{s}", &schema).replace("{unit}", unit);
        run(&mut s, &ddl).await;
    }
    let mut session: Box<dyn Session> = Box::new(session().await.expect("it connects"));
    let mut read = Vec::new();
    for column in ["body", "data"] {
        let row = RowId(vec![
            ("id".into(), "1".into()),
            ("part".into(), "it's".into()),
        ]);
        let mut panel = ValuePanel::open(session, ENGINE, &schema, "t", row, column)
            .await
            .expect("opens");
        read.push(panel.first_part());
        read.push(panel.next_part().await.expect("reads on"));
        session = panel.into_session();
    }
    run(&mut s, &format!("drop schema {schema} cascade")).await;

    let cut = CHUNK_SIZE as usize;
    let body: Vec<char> = unit.repeat(20_000).chars().collect();
    let text = |part: &[char]| Content::Text(part.iter().collect());
    let data = [0x00, 0xFF].repeat(40_000);
    let bytes = |part: &[u8]| Content::Binary(part.to_vec());
    let expected = [
        (text(&body[..cut]), true),
        (text(&body[cut..]), false),
        (bytes(&data[..cut]), true),
        (bytes(&data[cut..]), false),
    ];
    let expected = expected.map(|(content, more)| Part {
        content,
        size: 80_000,
        more,
    });
    assert!(read == expected, "a part differs");
}
