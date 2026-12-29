use df_driver_api::{ColumnDefault::Expression, ConstraintDefinition};

use super::diff::differences;
use super::read::move_to;
use super::*;

fn column(name: &str, type_name: &str, not_null: bool) -> ColumnDefinition {
    ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        not_null,
        ..ColumnDefinition::default()
    }
}

fn defaulted(type_name: &str, default: ColumnDefault) -> ColumnDefinition {
    ColumnDefinition {
        default,
        ..column("c", type_name, false)
    }
}

/// A `btree` index on table `t` of the target, as the catalog describes it.
fn index(name: &str, elements: &str) -> IndexDefinition {
    IndexDefinition {
        schema: "b".to_owned(),
        name: name.to_owned(),
        table: "t".to_owned(),
        unique: false,
        method: "btree".to_owned(),
        elements: elements.to_owned(),
        comment: None,
        tablespace: None,
        clustered: false,
        replica_identity: false,
    }
}

fn table(
    name: &str,
    columns: &[ColumnDefinition],
    indexes: &[IndexDefinition],
) -> (String, TableDefinition) {
    let definition = TableDefinition {
        ordinary: true,
        comment: None,
        columns: columns.to_vec(),
        constraints: Vec::new(),
        indexes: indexes.to_vec(),
        ..TableDefinition::default()
    };
    (name.to_owned(), definition)
}

/// What differs, the origin, the target, and the script without and with destructive
/// statements.
type Case<'a> = (
    &'a str,
    Vec<(String, TableDefinition)>,
    Vec<(String, TableDefinition)>,
    &'a [&'a str],
    &'a [&'a str],
);

fn check(cases: Vec<Case>) {
    for (name, origin, target, safe, destructive) in cases {
        let comparison = Comparison {
            not_compared: Vec::new(),
            target: "b".to_owned(),
            differences: differences(&origin, &target),
            skipped: Vec::new(),
        };
        assert_eq!(comparison.statements(false), safe, "{name}");
        assert_eq!(
            comparison.statements(true),
            destructive,
            "{name}, destructive"
        );
        assert_eq!(
            comparison.confirmation(false).is_some(),
            !safe.is_empty(),
            "{name}"
        );
    }
}

#[test]
fn comments_are_not_compared() {
    let plain = vec![table("t", &[column("id", "integer", true)], &[])];
    let mut commented = plain.clone();
    commented[0].1.comment = Some("things".to_owned());
    commented[0].1.columns[0].comment = Some("the key".to_owned());
    assert_eq!(differences(&commented, &plain), []);
    assert_eq!(differences(&plain, &commented), []);
}

#[test]
fn scripts_each_kind_of_column_difference() {
    let id = || column("id", "integer", true);
    let t = |columns: &[ColumnDefinition]| vec![table("t", columns, &[])];
    let both = |statements| (statements, statements);
    let case = |name, origin: ColumnDefinition, target: ColumnDefinition, script| -> Case {
        let (safe, destructive) = both(script);
        (name, t(&[origin]), t(&[target]), safe, destructive)
    };
    let text = || column("c", "text", false);
    let zero = || Expression("0".to_owned());
    check(vec![
        ("nothing", t(&[id()]), t(&[id()]), &[], &[]),
        ("no tables", Vec::new(), Vec::new(), &[], &[]),
        (
            "missing column",
            t(&[id(), column("price", "numeric(10,2)", false)]),
            t(&[id()]),
            &["alter table b.t add column price numeric(10,2)"],
            &["alter table b.t add column price numeric(10,2)"],
        ),
        (
            "extra column",
            t(&[id()]),
            t(&[id(), text()]),
            &[],
            &["alter table b.t drop column c"],
        ),
        case(
            "type",
            column("c", "bigint", false),
            column("c", "integer", false),
            &["alter table b.t alter column c type bigint"],
        ),
        case(
            "collation",
            ColumnDefinition {
                collation: Some("pg_catalog.\"C\"".to_owned()),
                ..text()
            },
            text(),
            &["alter table b.t alter column c type text collate pg_catalog.\"C\""],
        ),
        case(
            "set not null",
            column("c", "text", true),
            text(),
            &["alter table b.t alter column c set not null"],
        ),
        case(
            "drop not null",
            text(),
            column("c", "text", true),
            &["alter table b.t alter column c drop not null"],
        ),
        case(
            "set default",
            defaulted("integer", zero()),
            defaulted("integer", ColumnDefault::None),
            &["alter table b.t alter column c set default 0"],
        ),
        case(
            "drop default",
            defaulted("integer", ColumnDefault::None),
            defaulted("integer", zero()),
            &["alter table b.t alter column c drop default"],
        ),
        case(
            "the old default is out of the way of the new type",
            defaulted("integer", zero()),
            defaulted("text", Expression("'x'::text".to_owned())),
            &[
                "alter table b.t alter column c drop default",
                "alter table b.t alter column c type integer",
                "alter table b.t alter column c set default 0",
            ],
        ),
        case(
            "identity is left to the user",
            defaulted("integer", ColumnDefault::Identity { always: true }),
            defaulted("integer", ColumnDefault::None),
            &[],
        ),
    ]);
}

#[test]
fn scripts_each_kind_of_index_difference() {
    let t = |indexes: &[IndexDefinition]| vec![table("t", &[], indexes)];
    let plain = || index("i", "(name, \"Full Name\")");
    let descending = || index("i", "(name DESC)");
    let expression = || index("e", "(lower(name)) WHERE (name IS NOT NULL)");
    check(vec![
        ("same", t(&[plain()]), t(&[plain()]), &[], &[]),
        (
            "missing plain index",
            t(&[plain()]),
            t(&[]),
            &["create index i on b.t (name, \"Full Name\")"],
            &["create index i on b.t (name, \"Full Name\")"],
        ),
        (
            "missing expression and sorted indexes",
            t(&[expression(), descending()]),
            t(&[]),
            &[
                "create index e on b.t (lower(name)) where (name is not null)",
                "create index i on b.t (name desc)",
            ],
            &[
                "create index e on b.t (lower(name)) where (name is not null)",
                "create index i on b.t (name desc)",
            ],
        ),
        ("extra", t(&[]), t(&[plain()]), &[], &["drop index b.i"]),
        (
            "changed",
            t(&[descending()]),
            t(&[plain()]),
            &[],
            &["drop index b.i", "create index i on b.t (name desc)"],
        ),
    ]);
}

#[test]
fn creates_and_drops_whole_tables_in_dependency_order() {
    let referencing = |name: &str, to: &str| {
        let (name, mut definition) = table(name, &[column("p", "integer", false)], &[]);
        definition.constraints.push(ConstraintDefinition {
            name: "fk".to_owned(),
            definition: format!("FOREIGN KEY (p) REFERENCES b.{to}(id)"),
            references: Some(("b".to_owned(), to.to_owned())),
        });
        (name, definition)
    };
    let parent = || table("parent", &[column("id", "integer", true)], &[]);
    let tables = || vec![referencing("child", "parent"), parent()];
    let create: &[&str] = &[
        "create table b.parent (\n    id integer not null\n)",
        "create table b.child (\n    p integer,\n    constraint fk FOREIGN KEY (p) \
         REFERENCES b.parent(id)\n)",
    ];
    check(vec![
        (
            "missing in the target",
            tables(),
            Vec::new(),
            create,
            create,
        ),
        (
            "missing in the origin",
            Vec::new(),
            vec![parent(), referencing("child", "parent")],
            &[],
            &["drop table b.child", "drop table b.parent"],
        ),
    ]);
}

#[test]
fn an_origin_definition_reads_as_one_of_the_target() {
    let (_, mut definition) = table(
        "t",
        &[defaulted(
            "a.color",
            Expression("'red'::a.color".to_owned()),
        )],
        &[IndexDefinition {
            schema: "a".to_owned(),
            unique: true,
            ..index("i", "(c) WHERE (c <> 'red'::a.color)")
        }],
    );
    definition.constraints.push(ConstraintDefinition {
        name: "fk".to_owned(),
        definition: "FOREIGN KEY (c) REFERENCES a.p(id)".to_owned(),
        references: Some(("a".to_owned(), "p".to_owned())),
    });
    move_to(&mut definition, "a", "b");
    assert_eq!(definition.columns[0].type_name, "b.color");
    assert_eq!(
        definition.columns[0].default,
        Expression("'red'::b.color".to_owned())
    );
    assert_eq!(definition.indexes[0].schema, "b");
    assert_eq!(
        definition.indexes[0].elements,
        "(c) WHERE (c <> 'red'::b.color)"
    );
    assert_eq!(
        definition.constraints[0].definition,
        "FOREIGN KEY (c) REFERENCES b.p(id)"
    );
    assert_eq!(
        definition.constraints[0].references,
        Some(("b".to_owned(), "p".to_owned()))
    );
}
