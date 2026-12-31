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

/// Of the schema `a` with `b`.
fn comparison(
    origin: Vec<(String, TableDefinition)>,
    target: Vec<(String, TableDefinition)>,
) -> Comparison {
    Comparison::of(("a", origin), ("b", target), Vec::new())
}

fn check(cases: Vec<Case>) {
    for (name, origin, target, safe, destructive) in cases {
        let comparison = comparison(origin, target);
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
fn what_is_left_out_keeps_the_target_as_it_is() {
    let id = || column("id", "integer", true);
    let price = column("price", "numeric", false);
    let mut comparison = comparison(
        vec![table("t", &[id(), price], &[index("t_id", "(id)")])],
        vec![
            table("t", &[id(), column("old", "text", false)], &[]),
            table("u", &[id()], &[]),
        ],
    );
    let drop_u = "drop table b.u";
    assert_eq!(comparison.statements(true).len(), 4);

    // The missing column, the extra one and the missing index.
    comparison.left_out.extend([0, 1, 2]);
    assert_eq!(comparison.statements(true), [drop_u]);
    assert!(comparison.confirmation(false).is_none());
    let confirmation = comparison.confirmation(true).expect("a table to drop");
    assert_eq!(confirmation.script(), format!("{drop_u};"));
}

#[test]
fn an_index_is_left_out_with_a_column_it_uses() {
    let id = || column("id", "integer", true);
    let text = |name: &str| column(name, "text", false);
    for elements in [
        "(price)",
        "(id, \"price\" DESC)",
        "(lower((price)::text))",
        "(id) INCLUDE (price)",
        "(id) WHERE (price IS NOT NULL)",
    ] {
        let mut comparison = comparison(
            vec![table(
                "t",
                &[id(), text("price")],
                &[index("on_price", elements), index("on_id", "(id)")],
            )],
            vec![table("t", &[id()], &[])],
        );
        comparison.left_out.insert(0);
        assert_eq!(
            comparison.statements(true),
            ["create index on_id on b.t (id)"],
            "missing column, {elements}"
        );
        comparison.left_out.clear();
        assert_eq!(comparison.statements(true).len(), 3, "{elements}");

        let mut comparison = self::comparison(
            vec![table("t", &[id()], &[])],
            vec![table(
                "t",
                &[id(), text("price")],
                &[index("on_price", elements), index("on_id", "(id)")],
            )],
        );
        comparison.left_out.insert(0);
        assert_eq!(
            comparison.statements(true),
            ["drop index b.on_id"],
            "extra column, {elements}"
        );
    }
}

#[test]
fn a_name_that_is_not_the_column_holds_no_index() {
    let id = || column("id", "integer", true);
    for (name, elements) in [
        ("text", "(((id)::text))"),
        ("lower", "(lower(id))"),
        ("last", "(id DESC NULLS LAST)"),
        ("Price", "(price)"),
        ("price", "(\"Price\")"),
        ("price", "(id) WHERE (id <> 'price'::text)"),
    ] {
        let mut comparison = comparison(
            vec![table(
                "t",
                &[id(), column(name, "text", false)],
                &[index("i", elements)],
            )],
            vec![table("t", &[id()], &[])],
        );
        comparison.left_out.insert(0);
        assert_eq!(comparison.statements(true).len(), 1, "{name} in {elements}");
    }
}

#[test]
fn a_generated_column_is_never_scripted() {
    let generated = ColumnDefault::Generated {
        expression: "1".to_owned(),
        stored: true,
    };
    for (from, to, scripted) in [
        (ColumnDefault::None, Expression("1".to_owned()), true),
        (generated.clone(), ColumnDefault::None, false),
        (ColumnDefault::None, generated, false),
    ] {
        let side = |default| vec![table("t", &[defaulted("integer", default)], &[])];
        let comparison = comparison(side(to), side(from));
        let [difference] = &comparison.differences[..] else {
            panic!("one difference: {:?}", comparison.differences);
        };
        assert_eq!(difference.is_scripted(), scripted);
        assert_eq!(!comparison.statements(true).is_empty(), scripted);
    }
}

#[test]
fn each_side_of_a_table_is_scripted_in_its_own_schema() {
    let id = || column("id", "integer", true);
    let comparison = comparison(
        vec![table("t", &[id()], &[]), table("new", &[id()], &[])],
        vec![table("old", &[id()], &[]), table("t", &[id()], &[])],
    );
    let scripts: Vec<_> = comparison
        .tables
        .iter()
        .map(|table| comparison.table_scripts(table))
        .collect();
    let of = |name: &str| {
        Some(format!(
            "create table {name} (\n    id integer not null\n);\n"
        ))
    };
    assert_eq!(
        scripts,
        [
            [of("a.t"), of("b.t")],
            [of("a.new"), None],
            [None, of("b.old")],
        ]
    );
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
