//! The script of a whole schema, against a scripted session.

use df_driver_api::{
    ColumnDefinition, Engine, IndexDefinition, SequenceDefinition, TableDefinition, TableEntry,
    TypeDefinition, TypeKind, ViewDefinition,
};

use super::schema_ddl;
use crate::test_session::Scripted;

pub(super) fn table(columns: &[&str], indexes: Vec<IndexDefinition>) -> TableDefinition {
    TableDefinition {
        ordinary: true,
        columns: columns
            .iter()
            .map(|name| ColumnDefinition {
                name: (*name).to_owned(),
                type_name: "integer".to_owned(),
                ..ColumnDefinition::default()
            })
            .collect(),
        indexes,
        ..TableDefinition::default()
    }
}

pub(super) fn index(table: &str, name: &str) -> IndexDefinition {
    IndexDefinition {
        schema: "a".to_owned(),
        name: name.to_owned(),
        table: table.to_owned(),
        unique: false,
        method: "btree".to_owned(),
        elements: "(x)".to_owned(),
        comment: None,
        tablespace: None,
        clustered: false,
        replica_identity: false,
    }
}

pub(super) fn view(name: &str, materialized: bool, reads: &[(&str, &str)]) -> ViewDefinition {
    ViewDefinition {
        schema: "a".to_owned(),
        name: name.to_owned(),
        materialized,
        source: format!("select {name};"),
        comment: None,
        options: Vec::new(),
        reads: reads
            .iter()
            .map(|(schema, name)| ((*schema).to_owned(), (*name).to_owned()))
            .collect(),
    }
}

fn with_a_table() -> Scripted {
    let mut session = Scripted::default();
    session.objects.tables.push(TableEntry {
        name: "t".to_owned(),
        ..TableEntry::default()
    });
    session
        .tables
        .push(("t".to_owned(), table(&["x"], vec![index("t", "t_x")])));
    session
}

const TABLE_SCRIPT: &str = "create schema if not exists a;\n\
    create table a.t (\n    x integer\n);\n\
    create index t_x on a.t (x);\n";

pub(super) async fn script(session: &mut Scripted) -> String {
    schema_ddl(Engine::Postgres, session, "a")
        .await
        .expect("scripts")
}

#[tokio::test]
async fn a_schema_without_views_has_only_its_tables() {
    assert_eq!(script(&mut with_a_table()).await, TABLE_SCRIPT);
}

#[tokio::test]
async fn views_follow_the_tables_and_the_views_they_read() {
    let mut session = with_a_table();
    // `first` sorts after `by_first`, which reads it.
    session.objects.views = vec!["by_first".to_owned(), "first".to_owned()];
    session.objects.materialized_views = vec!["m".to_owned()];
    session.views = vec![
        view("by_first", false, &[("a", "first")]),
        // Another schema's `by_first` is not this one.
        view("first", false, &[("a", "t"), ("b", "by_first")]),
        view("m", true, &[("a", "by_first")]),
    ];
    session
        .tables
        .push(("m".to_owned(), table(&["x"], vec![index("m", "m_x")])));

    let views = "create view a.first as\nselect first;\n\
        create view a.by_first as\nselect by_first;\n\
        create materialized view a.m as\nselect m\nwith no data;\n\
        create index m_x on a.m (x);\n";
    assert_eq!(script(&mut session).await, format!("{TABLE_SCRIPT}{views}"));
    assert_eq!(session.sent, ["list a"]);
}

#[tokio::test]
async fn a_materialized_view_comes_before_the_view_that_reads_it() {
    let mut session = Scripted::default();
    session.objects.views = vec!["v".to_owned()];
    session.objects.materialized_views = vec!["m".to_owned()];
    session.views = vec![view("v", false, &[("a", "m")]), view("m", true, &[])];

    assert_eq!(
        script(&mut session).await,
        "create schema if not exists a;\n\
         create materialized view a.m as\nselect m\nwith no data;\n\
         create view a.v as\nselect v;\n"
    );
}

#[tokio::test]
async fn a_table_comes_with_its_comments() {
    let mut session = with_a_table();
    let definition = &mut session.tables[0].1;
    definition.comment = Some("things".to_owned());
    definition.columns[0].comment = Some("size".to_owned());

    assert_eq!(
        script(&mut session).await,
        "create schema if not exists a;\n\
         create table a.t (\n    x integer\n);\n\
         comment on table a.t is 'things';\n\
         comment on column a.t.x is 'size';\n\
         create index t_x on a.t (x);\n"
    );
}

fn sequence(name: &str, owned_by: Option<(&str, &str)>) -> SequenceDefinition {
    SequenceDefinition {
        schema: "a".to_owned(),
        name: name.to_owned(),
        data_type: "bigint".to_owned(),
        start: 1,
        increment: 1,
        min_value: 1,
        max_value: i64::MAX,
        cache: 1,
        cycle: false,
        comment: None,
        owned_by: owned_by.map(|(table, column)| (table.to_owned(), column.to_owned())),
    }
}

#[tokio::test]
async fn sequences_come_before_the_tables_and_are_owned_after_them() {
    let mut session = with_a_table();
    session.types = vec![TypeDefinition {
        name: "mood".to_owned(),
        kind: TypeKind::Enum { labels: Vec::new() },
        depends_on: Vec::new(),
    }];
    session.sequences = vec![
        SequenceDefinition {
            start: 100,
            comment: Some("numbers".to_owned()),
            ..sequence("free", None)
        },
        sequence("owned", Some(("t", "x"))),
    ];
    session.objects.views = vec!["v".to_owned()];
    session.views = vec![ViewDefinition {
        source: "select nextval('a.free');".to_owned(),
        ..view("v", false, &[])
    }];

    assert_eq!(
        script(&mut session).await,
        "create schema if not exists a;\n\
         create type a.mood as enum ();\n\
         create sequence a.free start with 100;\n\
         comment on sequence a.free is 'numbers';\n\
         create sequence a.owned;\n\
         create table a.t (\n    x integer\n);\n\
         create index t_x on a.t (x);\n\
         alter sequence a.owned owned by a.t.x;\n\
         create view a.v as\nselect nextval('a.free');\n"
    );
}

/// A foreign table's definition: neither ordinary nor partitioned.
fn foreign() -> TableDefinition {
    TableDefinition::default()
}

#[tokio::test]
async fn a_sequence_of_a_left_out_table_is_created_without_an_owner() {
    let mut session = with_a_table();
    session.objects.tables.push(TableEntry {
        name: "remote".to_owned(),
        ..TableEntry::default()
    });
    session.tables.push(("remote".to_owned(), foreign()));
    session.sequences = vec![sequence("s", Some(("remote", "x")))];

    assert_eq!(
        script(&mut session).await,
        "-- not included, a foreign table: a.remote\n\
         create schema if not exists a;\n\
         create sequence a.s;\n\
         create table a.t (\n    x integer\n);\n\
         create index t_x on a.t (x);\n"
    );
}

#[tokio::test]
async fn views_that_need_a_left_out_table_are_left_out_too() {
    let mut session = with_a_table();
    session.objects.tables.push(TableEntry {
        name: "remote".to_owned(),
        ..TableEntry::default()
    });
    session.tables.push(("remote".to_owned(), foreign()));
    // `above` sorts before the views it needs.
    session.objects.views = ["above", "kept", "over_remote"].map(str::to_owned).to_vec();
    session.objects.materialized_views = vec!["m".to_owned()];
    session.views = vec![
        view("above", false, &[("a", "t"), ("a", "m")]),
        // Another schema's `remote` is not this one.
        view("kept", false, &[("b", "remote")]),
        view("over_remote", false, &[("a", "remote")]),
        view("m", true, &[("a", "over_remote")]),
    ];
    session
        .tables
        .push(("m".to_owned(), table(&["x"], vec![index("m", "m_x")])));

    let notes = "-- not included, a foreign table: a.remote\n\
        -- not included, reads a.remote, which is not included: a.over_remote\n\
        -- not included, reads a.over_remote, which is not included: a.m\n\
        -- not included, reads a.m, which is not included: a.above\n";
    let kept = "create view a.kept as\nselect kept;\n";
    assert_eq!(
        script(&mut session).await,
        format!("{notes}{TABLE_SCRIPT}{kept}")
    );
}
