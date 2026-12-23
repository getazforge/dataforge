//! Scripts of partitioned tables and partitions, against a scripted session.

use df_driver_api::{
    ColumnDefault, ConstraintDefinition, Engine, PartitionOf, TableDefinition, TableEntry,
};

use super::tests::{index, script, table, view};
use super::{schema_ddl, table_ddl};
use crate::CoreError;
use crate::test_session::Scripted;

fn partitioned(definition: TableDefinition, key: &str, partitions: &[&str]) -> TableDefinition {
    TableDefinition {
        ordinary: false,
        partition_key: Some(key.to_owned()),
        partitions: partitions
            .iter()
            .map(|name| ("a".to_owned(), (*name).to_owned()))
            .collect(),
        ..definition
    }
}

/// `definition` as a partition of `parent`, in the schema `a`.
fn partition(definition: TableDefinition, parent: &str, bound: &str) -> TableDefinition {
    TableDefinition {
        partition_of: Some(PartitionOf {
            schema: "a".to_owned(),
            table: parent.to_owned(),
            bound: bound.to_owned(),
        }),
        ..definition
    }
}

/// A partition that adds nothing to `parent`.
fn plain(parent: &str, bound: &str) -> TableDefinition {
    partition(table(&[], Vec::new()), parent, bound)
}

fn constraint(name: &str, definition: &str, references: Option<&str>) -> ConstraintDefinition {
    ConstraintDefinition {
        name: name.to_owned(),
        definition: definition.to_owned(),
        references: references.map(|table| ("a".to_owned(), table.to_owned())),
    }
}

/// `events`, split by range into `events_1`, the default `events_other` and `events_2`,
/// itself split into `events_2a`. The listing is as the server gives it: a partition
/// that is partitioned is also an entry of its own.
fn events() -> Scripted {
    let mut session = Scripted::default();
    let mut root = partitioned(
        table(&["at", "kind"], vec![index("events", "events_kind")]),
        "RANGE (at)",
        &["events_1", "events_2", "events_other"],
    );
    root.comment = Some("things".to_owned());
    root.constraints = vec![constraint("positive", "CHECK ((at > 0))", None)];
    // What a partition inherits is not in its definition; this one adds to it.
    let mut first = partition(
        table(&["kind"], vec![index("events_1", "events_1_own")]),
        "events",
        "FOR VALUES FROM (1) TO (10)",
    );
    first.columns[0].not_null = true;
    first.columns[0].default = ColumnDefault::Expression("7".to_owned());
    first.columns[0].comment = Some("seven".to_owned());
    first.constraints = vec![constraint("small", "CHECK ((kind < 10))", None)];
    let second = partitioned(
        plain("events", "FOR VALUES FROM (10) TO (20)"),
        "LIST (kind)",
        &["events_2a"],
    );
    session.tables = [
        ("events", root),
        ("events_1", first),
        ("events_2", second),
        ("events_2a", plain("events_2", "FOR VALUES IN (1)")),
        ("events_other", plain("events", "DEFAULT")),
    ]
    .map(|(name, definition)| (name.to_owned(), definition))
    .to_vec();
    session.objects.tables = vec![
        TableEntry {
            name: "events".to_owned(),
            partitions: ["events_1", "events_2", "events_other"]
                .map(str::to_owned)
                .to_vec(),
            partitioned: true,
        },
        TableEntry {
            name: "events_2".to_owned(),
            partitions: vec!["events_2a".to_owned()],
            partitioned: true,
        },
    ];
    session
}

/// The statements of [`events`] created in `schema`.
fn events_script(schema: &str) -> String {
    "create table {s}.events (\n    at integer,\n    kind integer,\n    \
     constraint positive CHECK ((at > 0))\n) partition by RANGE (at);\n\
     comment on table {s}.events is 'things';\n\
     create index events_kind on {s}.events (x);\n\
     create table {s}.events_1 partition of {s}.events (\n    kind default 7 not null,\n    \
     constraint small CHECK ((kind < 10))\n) FOR VALUES FROM (1) TO (10);\n\
     comment on column {s}.events_1.kind is 'seven';\n\
     create index events_1_own on {s}.events_1 (x);\n\
     create table {s}.events_2 partition of {s}.events FOR VALUES FROM (10) TO (20) \
     partition by LIST (kind);\n\
     create table {s}.events_2a partition of {s}.events_2 FOR VALUES IN (1);\n\
     create table {s}.events_other partition of {s}.events DEFAULT;\n"
        .replace("{s}", schema)
}

async fn one(session: &mut Scripted, name: &str, target: &str) -> Result<String, CoreError> {
    table_ddl(Engine::Postgres, session, "a", name, target).await
}

#[tokio::test]
async fn a_partitioned_table_comes_with_its_partitions() {
    let mut session = events();
    for target in ["a", "b"] {
        let script = one(&mut session, "events", target).await.expect("scripts");
        assert_eq!(script, events_script(target));
    }
}

#[tokio::test]
async fn a_partition_comes_alone_and_stays_with_its_parent() {
    let mut session = events();
    let cases = [
        (
            "events_other",
            "a",
            "create table a.events_other partition of a.events DEFAULT;\n",
        ),
        (
            "events_other",
            "b",
            "create table b.events_other partition of a.events DEFAULT;\n",
        ),
        (
            "events_2",
            "b",
            "create table b.events_2 partition of a.events FOR VALUES FROM (10) TO (20) \
             partition by LIST (kind);\n\
             create table b.events_2a partition of b.events_2 FOR VALUES IN (1);\n",
        ),
    ];
    for (name, target, expected) in cases {
        let script = one(&mut session, name, target).await.expect("scripts");
        assert_eq!(script, expected, "{name} in {target}");
    }
}

#[tokio::test]
async fn a_schema_script_has_each_partition_once_after_its_parent() {
    let mut session = events();
    session.objects.views = vec!["v".to_owned()];
    session.views = vec![view("v", false, &[("a", "events"), ("a", "events_2a")])];

    assert_eq!(
        script(&mut session).await,
        format!(
            "create schema if not exists a;\n{}create view a.v as\nselect v;\n",
            events_script("a")
        )
    );
}

#[tokio::test]
async fn foreign_keys_to_and_from_partitioned_tables_order_the_script() {
    let mut session = events();
    // `audit` points to a partition of `events`, which points to `z_kinds`.
    let mut audit = table(&["x"], Vec::new());
    audit.constraints = vec![constraint(
        "audit_at",
        "FOREIGN KEY (x) REFERENCES a.events_1(at)",
        Some("events_1"),
    )];
    session.tables[0].1.constraints = vec![constraint(
        "events_kind_fk",
        "FOREIGN KEY (kind) REFERENCES a.z_kinds(id)",
        Some("z_kinds"),
    )];
    session.tables.push(("audit".to_owned(), audit));
    session
        .tables
        .push(("z_kinds".to_owned(), table(&["id"], Vec::new())));
    for name in ["audit", "z_kinds"] {
        session.objects.tables.push(TableEntry {
            name: name.to_owned(),
            ..TableEntry::default()
        });
    }

    let script = script(&mut session).await;
    let created: Vec<&str> = script
        .lines()
        .filter_map(|line| line.strip_prefix("create table a."))
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(
        created,
        [
            "z_kinds",
            "events",
            "events_1",
            "events_2",
            "events_2a",
            "events_other",
            "audit"
        ]
    );
    assert!(!script.contains("alter table"), "{script}");
}

#[tokio::test]
async fn a_foreign_partition_is_only_named() {
    let mut session = events();
    session.tables[4].1 = TableDefinition {
        ordinary: false,
        ..plain("events", "DEFAULT")
    };
    let note = "-- not included, a foreign table: a.events_other\n";

    let table = one(&mut session, "events", "a").await.expect("scripts");
    let schema = schema_ddl(Engine::Postgres, &mut session, "a")
        .await
        .expect("scripts");
    let alone = one(&mut session, "events_other", "a").await;

    for script in [table, schema] {
        assert!(script.starts_with(note), "{script}");
        assert!(!script.contains("create table a.events_other"), "{script}");
    }
    assert!(matches!(alone, Err(CoreError::NoDdl(_))), "{alone:?}");
}

#[tokio::test]
async fn a_partition_of_a_table_of_another_schema_is_scripted_on_its_own() {
    let mut session = Scripted::default();
    let mut other = plain("events", "DEFAULT");
    other.partition_of.as_mut().expect("a partition").schema = "b".to_owned();
    session.tables = vec![("here".to_owned(), other)];
    // Listed under its parent's name, which is no table of this schema.
    session.objects.tables = vec![TableEntry {
        name: "events".to_owned(),
        partitions: vec!["here".to_owned()],
        partitioned: true,
    }];

    assert_eq!(
        script(&mut session).await,
        "create schema if not exists a;\n\
         create table a.here partition of b.events DEFAULT;\n"
    );
}

#[tokio::test]
async fn a_partition_of_another_schema_goes_with_its_table_but_not_its_schema() {
    let mut session = Scripted::default();
    let mut root = partitioned(table(&["at"], Vec::new()), "RANGE (at)", &[]);
    root.partitions = vec![("b".to_owned(), "far".to_owned())];
    session.tables = vec![
        ("events".to_owned(), root),
        ("far".to_owned(), plain("events", "DEFAULT")),
    ];
    session.objects.tables = vec![TableEntry {
        name: "events".to_owned(),
        partitioned: true,
        ..TableEntry::default()
    }];
    let parent = |schema: &str| {
        format!("create table {schema}.events (\n    at integer\n) partition by RANGE (at);\n")
    };

    for (target, partition) in [
        ("a", "create table b.far partition of a.events DEFAULT;\n"),
        ("c", "create table c.far partition of c.events DEFAULT;\n"),
    ] {
        let script = one(&mut session, "events", target).await.expect("scripts");
        assert_eq!(script, format!("{}{partition}", parent(target)));
    }
    assert_eq!(
        script(&mut session).await,
        format!(
            "-- not included, a partition in another schema: b.far\n\
             create schema if not exists a;\n{}",
            parent("a")
        )
    );
}
