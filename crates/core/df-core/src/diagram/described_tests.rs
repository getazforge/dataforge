use df_driver_api::{
    ColumnDefinition, ConstraintDefinition, ForeignKey, IndexDefinition, IndexInfo, KeyInfo,
    PartitionOf, SchemaObjects, TableDefinition, TableDetails, TableEntry,
};

use super::described::shown;
use super::*;
use crate::test_session::Scripted;

fn column(name: &str, type_name: &str, not_null: bool) -> ColumnDefinition {
    ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        not_null,
        ..ColumnDefinition::default()
    }
}

fn constraint(definition: &str, references: Option<(&str, &str)>) -> ConstraintDefinition {
    ConstraintDefinition {
        name: "c".to_owned(),
        definition: definition.to_owned(),
        references: references.map(|(schema, table)| (schema.to_owned(), table.to_owned())),
    }
}

/// `t (a, "b c", d)`, with a key of two columns, a check, a key to itself and an index.
fn definition() -> TableDefinition {
    TableDefinition {
        columns: vec![
            column("a", "integer", true),
            column("b c", "text", true),
            column("d", "numeric(10,2)", false),
        ],
        constraints: vec![
            constraint("PRIMARY KEY (\"b c\", a) INCLUDE (d)", None),
            constraint("UNIQUE (d)", None),
            constraint("CHECK ((a > 0))", None),
            constraint(
                "FOREIGN KEY (d, a) REFERENCES s.t(\"b c\", a) ON DELETE CASCADE",
                Some(("s", "t")),
            ),
        ],
        indexes: vec![IndexDefinition {
            schema: "s".to_owned(),
            name: "i".to_owned(),
            table: "t".to_owned(),
            unique: false,
            method: "btree".to_owned(),
            elements: "(d)".to_owned(),
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        }],
        ..TableDefinition::default()
    }
}

/// The same table as the explorer reads it.
fn details() -> TableDetails {
    let info = |name: &str, type_name: &str, nullable| ColumnInfo {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        nullable,
        enum_labels: Vec::new(),
    };
    let key = |columns: &[&str], primary| KeyInfo {
        name: "c".to_owned(),
        columns: columns.iter().map(|&name| name.to_owned()).collect(),
        primary,
    };
    TableDetails {
        columns: vec![
            info("a", "integer", false),
            info("b c", "text", false),
            info("d", "numeric(10,2)", true),
        ],
        keys: vec![key(&["d"], false), key(&["b c", "a"], true)],
        foreign_keys: vec![ForeignKey {
            name: "c".to_owned(),
            columns: vec!["d".to_owned(), "a".to_owned()],
            referenced_schema: "s".to_owned(),
            referenced_table: "t".to_owned(),
            referenced_columns: vec!["b c".to_owned(), "a".to_owned()],
        }],
        indexes: vec![IndexInfo {
            name: "i".to_owned(),
            unique: false,
        }],
        row_locator: Some("ctid".to_owned()),
    }
}

/// The diagram of `t` alone. Without `details`, describing the table fails.
async fn load(tables: Vec<(String, TableDefinition)>, details: Option<TableDetails>) -> Diagram {
    let session = Scripted {
        objects: SchemaObjects {
            tables: vec![TableEntry {
                name: "t".to_owned(),
                ..TableEntry::default()
            }],
            ..SchemaObjects::default()
        },
        tables,
        details,
        ..Scripted::default()
    };
    let loaded = Diagram::load(&mut Explorer::new(Box::new(session)), "s").await;
    loaded.expect("the table is read")
}

#[tokio::test]
async fn a_card_read_at_once_is_the_one_the_explorer_gives() {
    let at_once = load(vec![("t".to_owned(), definition())], None).await;
    let on_its_own = load(Vec::new(), Some(details())).await;

    let (card, expected) = (&at_once.nodes()[0], &on_its_own.nodes()[0]);
    assert_eq!(card.columns, expected.columns);
    assert_eq!(card.primary_key, ["b c", "a"]);
    assert_eq!(card.primary_key, expected.primary_key);
    assert_eq!(at_once.edges().len(), 1);
    assert_eq!(at_once.edges(), on_its_own.edges());
}

#[test]
fn reads_the_quotes_of_every_engine() {
    for key in [
        "PRIMARY KEY (\"b c\", a)",
        "PRIMARY KEY (`b c`, `a`)",
        "PRIMARY KEY CLUSTERED ([b c], [a])",
    ] {
        let mut definition = definition();
        definition.constraints = vec![constraint(key, None)];
        let shown = shown(&definition).expect(key);
        assert_eq!(shown.keys[0].columns, ["b c", "a"], "{key}");
    }
}

#[test]
fn a_definition_that_says_less_is_not_used() {
    type Change = fn(&mut TableDefinition);
    let cases: [(&str, Change); 6] = [
        ("a partition", |it| {
            it.partition_of = Some(PartitionOf {
                schema: "s".to_owned(),
                table: "parent".to_owned(),
                bound: "DEFAULT".to_owned(),
            });
        }),
        ("no type", |it| it.columns[2].type_name.clear()),
        ("a reference system", |it| {
            it.columns[2].type_name = "point srid 4326".to_owned();
        }),
        ("a key on a prefix", |it| {
            it.constraints[0].definition = "PRIMARY KEY (`b c`(10))".to_owned();
        }),
        ("a column it does not have", |it| {
            it.constraints[0].definition = "PRIMARY KEY (z)".to_owned();
        }),
        ("a key that may be null", |it| {
            it.columns[0].not_null = false
        }),
    ];
    for (case, change) in cases {
        let mut definition = definition();
        change(&mut definition);
        assert_eq!(shown(&definition), None, "{case}");
    }
}
