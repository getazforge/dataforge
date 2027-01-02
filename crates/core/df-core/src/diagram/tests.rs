use df_driver_api::Engine;
use df_driver_api::{
    ColumnDefinition, ColumnInfo, ForeignKey, SchemaObjects, TableDefinition, TableDetails,
    TableEntry,
};

use super::*;
use crate::schema::{Column, TableChange};
use crate::test_session::Scripted;

/// `(table, referenced schema, referenced table)` for each foreign key, named `fk0`, `fk1`…
pub(super) type Keys<'a> = &'a [(&'a str, &'a str, &'a str)];
type Tables<'a> = &'a [&'a str];
/// `(key name, table, referenced table)`, as `edges` reads them back.
type Edges<'a> = &'a [(&'a str, &'a str, &'a str)];
type Cells<'a> = &'a [(usize, usize)];

fn column(name: &str) -> ColumnInfo {
    ColumnInfo {
        name: name.to_owned(),
        type_name: "integer".to_owned(),
        nullable: true,
        enum_labels: Vec::new(),
    }
}

pub(super) fn diagram(tables: &[&str], keys: Keys<'_>) -> Diagram {
    let described = tables
        .iter()
        .map(|table| {
            let foreign_keys = keys
                .iter()
                .enumerate()
                .filter(|(_, (from, ..))| from == table)
                .map(|(index, (_, schema, to))| ForeignKey {
                    name: format!("fk{index}"),
                    columns: vec![format!("c{index}")],
                    referenced_schema: (*schema).to_owned(),
                    referenced_table: (*to).to_owned(),
                    referenced_columns: vec!["id".to_owned()],
                })
                .collect();
            let details = TableDetails {
                columns: vec![column("id")],
                foreign_keys,
                ..TableDetails::default()
            };
            Described::table(*table, details)
        })
        .collect();
    Diagram::from_tables("s", described)
}

fn names(diagram: &Diagram) -> Vec<&str> {
    diagram.nodes().iter().map(|n| n.table.as_str()).collect()
}

fn edges(diagram: &Diagram) -> Vec<(&str, &str, &str)> {
    diagram
        .edges()
        .iter()
        .map(|e| {
            (
                e.name.as_str(),
                e.table.as_str(),
                e.referenced_table.as_str(),
            )
        })
        .collect()
}

#[test]
fn builds_a_node_per_table_and_an_edge_per_foreign_key() {
    let cases: [(Tables<'_>, Keys<'_>, Edges<'_>); 5] = [
        (&[], &[], &[]),
        (&["a", "b"], &[], &[]),
        (&["a"], &[("a", "s", "a")], &[("fk0", "a", "a")]),
        (
            &["a", "b"],
            &[("b", "s", "a"), ("b", "s", "a")],
            &[("fk0", "b", "a"), ("fk1", "b", "a")],
        ),
        // Targets outside the diagram, even one named like a table in it.
        (&["a", "b"], &[("b", "other", "a"), ("b", "s", "z")], &[]),
    ];
    for (tables, keys, expected) in cases {
        let built = diagram(tables, keys);
        assert_eq!(names(&built), tables, "{keys:?}");
        assert_eq!(edges(&built), expected, "{keys:?}");
    }
}

#[test]
fn places_the_nodes_on_a_grid() {
    let cases: [(Tables<'_>, Cells<'_>); 3] = [
        (&["a"], &[(0, 0)]),
        (&["a", "b"], &[(0, 0), (1, 0)]),
        (
            &["a", "b", "c", "d", "e"],
            &[(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)],
        ),
    ];
    for (tables, expected) in cases {
        let positions: Vec<(usize, usize)> = diagram(tables, &[])
            .nodes()
            .iter()
            .map(|n| (n.position.column, n.position.row))
            .collect();
        assert_eq!(positions, expected);
    }
}

#[test]
fn removing_a_node_takes_its_edges_with_it() {
    let keys: Keys<'_> = &[("b", "s", "a"), ("c", "s", "c"), ("c", "s", "a")];
    let cases: [(&str, Tables<'_>, Edges<'_>); 4] = [
        ("a", &["b", "c"], &[("fk1", "c", "c")]),
        ("b", &["a", "c"], &[("fk1", "c", "c"), ("fk2", "c", "a")]),
        ("c", &["a", "b"], &[("fk0", "b", "a")]),
        (
            "missing",
            &["a", "b", "c"],
            &[("fk0", "b", "a"), ("fk1", "c", "c"), ("fk2", "c", "a")],
        ),
    ];
    for (removed, left, expected) in cases {
        let mut built = diagram(&["a", "b", "c"], keys);
        built.remove(removed);
        assert_eq!(names(&built), left, "removing {removed}");
        assert_eq!(edges(&built), expected, "removing {removed}");
    }
}

#[test]
fn a_new_column_is_pending_under_a_free_name() {
    let cases: [(&[&str], &str); 3] = [
        (&["id"], "column_name"),
        (&["column_name"], "column_name_1"),
        (&["column_name", "column_name_1"], "column_name_2"),
    ];
    for (existing, expected) in cases {
        let details = TableDetails {
            columns: existing.iter().map(|name| column(name)).collect(),
            ..TableDetails::default()
        };
        let edit = Diagram::from_tables("s", vec![Described::table("t", details)])
            .new_column("t")
            .expect("the diagram has `t`");
        let added = Column {
            name: expected.to_owned(),
            data_type: "integer".to_owned(),
            not_null: false,
        };
        assert_eq!(edit.changes(), [TableChange::AddColumn(added)]);
        assert_eq!(
            edit.confirmation(Engine::Postgres)
                .expect("PostgreSQL adds columns")
                .script(),
            format!("alter table s.t add column {expected} integer;")
        );
    }
}

#[derive(Debug)]
enum Change {
    Move(&'static str, usize, usize),
    Note(&'static str),
}

/// `a` opens at (0, 0) and `b` at (1, 0).
fn changed(changes: &[Change]) -> Diagram {
    let mut built = diagram(&["a", "b"], &[]);
    for change in changes {
        match *change {
            Change::Move(table, column, row) => {
                assert!(built.move_node(table, Position { column, row }));
            }
            Change::Note(text) => built.add_note(text, Position { column: 0, row: 1 }),
        }
    }
    built
}

fn positions(diagram: &Diagram) -> Vec<Position> {
    diagram.nodes().iter().map(|n| n.position).collect()
}

fn asks(lost: Vec<Loss>) -> DiagramCloseOutcome {
    DiagramCloseOutcome::NeedsAnswer(DiscardPrompt {
        question: "Discard unsaved layout changes?",
        lost,
    })
}

#[test]
fn closing_asks_only_for_what_would_be_lost() {
    let moved = |table: &str| Loss::MovedNode(table.to_owned());
    let note = |text: &str| Loss::Note(text.to_owned());
    let cases: [(&[Change], Vec<Loss>); 6] = [
        (&[], vec![]),
        (&[Change::Move("a", 3, 2)], vec![moved("a")]),
        (&[Change::Move("a", 3, 2), Change::Move("a", 0, 0)], vec![]),
        (&[Change::Move("b", 1, 0)], vec![]),
        (&[Change::Note("n")], vec![note("n")]),
        (
            &[Change::Note("n"), Change::Move("b", 2, 2)],
            vec![moved("b"), note("n")],
        ),
    ];
    for (changes, lost) in cases {
        let expected = if lost.is_empty() {
            DiagramCloseOutcome::Closed
        } else {
            asks(lost)
        };
        assert_eq!(changed(changes).close(None), expected, "{changes:?}");
    }
}

#[test]
fn cancel_keeps_the_layout_and_discard_throws_it_away() {
    let changes = [Change::Move("a", 3, 2), Change::Note("n")];
    let mut built = changed(&changes);
    let prompt = built.close(None);

    let stayed = built.close(Some(DiscardAnswer::Cancel));
    assert_eq!(stayed, DiagramCloseOutcome::StayedOpen);
    assert_eq!(positions(&built), positions(&changed(&changes)));
    assert_eq!(built.notes(), changed(&changes).notes());
    assert_eq!(built.close(None), prompt);

    let discarded = built.close(Some(DiscardAnswer::Discard));
    assert_eq!(discarded, DiagramCloseOutcome::Closed);
    assert_eq!(positions(&built), positions(&changed(&[])));
    assert_eq!(built.notes(), []);
    assert_eq!(built.close(None), DiagramCloseOutcome::Closed);
}

#[test]
fn moving_a_node_the_diagram_does_not_have_changes_nothing() {
    let mut built = changed(&[]);
    assert!(!built.move_node("missing", Position { column: 5, row: 5 }));
    assert_eq!(built.close(None), DiagramCloseOutcome::Closed);
}

#[tokio::test]
async fn loads_the_views_after_the_tables_with_their_comments() {
    let definition = |comment: Option<&str>, column_comment: Option<&str>| TableDefinition {
        comment: comment.map(str::to_owned),
        columns: vec![ColumnDefinition {
            name: "id".to_owned(),
            comment: column_comment.map(str::to_owned),
            ..ColumnDefinition::default()
        }],
        ..TableDefinition::default()
    };
    let session = Scripted {
        objects: SchemaObjects {
            tables: vec![TableEntry {
                name: "t".to_owned(),
                ..TableEntry::default()
            }],
            views: vec!["v".to_owned()],
            materialized_views: vec!["m".to_owned()],
            ..SchemaObjects::default()
        },
        details: Some(TableDetails {
            columns: vec![column("id")],
            ..TableDetails::default()
        }),
        // The driver has no definition of `m`: it goes without comments.
        tables: vec![
            ("t".to_owned(), definition(Some("All of them"), None)),
            ("v".to_owned(), definition(None, Some("The number"))),
        ],
        ..Scripted::default()
    };
    let built = Diagram::load(&mut Explorer::new(Box::new(session)), "s")
        .await
        .expect("the schema is read");

    let nodes = built.nodes().iter();
    let shown: Vec<_> = nodes
        .map(|node| {
            assert_eq!(node.columns, [column("id")]);
            let comment = node.comments.columns.get("id");
            (
                node.table.as_str(),
                &node.kind,
                node.comments.own.as_deref(),
                comment.map(String::as_str),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("t", &ObjectKind::Table, Some("All of them"), None),
            ("v", &ObjectKind::View, None, Some("The number")),
            ("m", &ObjectKind::MaterializedView, None, None),
        ]
    );
}

#[tokio::test]
async fn a_table_whose_definition_is_refused_is_the_only_one_without_comments() {
    let names = ["a", "refused", "z"];
    let session = Scripted {
        objects: SchemaObjects {
            tables: names
                .map(|name| TableEntry {
                    name: name.to_owned(),
                    ..TableEntry::default()
                })
                .into(),
            ..SchemaObjects::default()
        },
        details: Some(TableDetails::default()),
        tables: names
            .map(|name| {
                let definition = TableDefinition {
                    comment: Some(format!("about {name}")),
                    ..TableDefinition::default()
                };
                (name.to_owned(), definition)
            })
            .into(),
        refused: vec!["refused".to_owned()],
        ..Scripted::default()
    };
    let built = Diagram::load(&mut Explorer::new(Box::new(session)), "s")
        .await
        .expect("the schema is read");

    let nodes = built.nodes().iter();
    let comments: Vec<_> = nodes.map(|node| node.comments.own.as_deref()).collect();
    assert_eq!(comments, [Some("about a"), None, Some("about z")]);
}

#[test]
fn a_view_takes_no_new_column() {
    let view = Described {
        kind: ObjectKind::View,
        ..Described::table("v", TableDetails::default())
    };
    let built = Diagram::from_tables("s", vec![view]);
    assert!(built.new_column("v").is_none());
    let offered = NodeAction::ALL.map(|action| built.nodes()[0].offers(action));
    assert_eq!(offered, [true, false]);
}

#[test]
fn the_new_column_is_the_one_typed() {
    let mut edit = diagram(&["t"], &[]).new_column("t").expect("it has `t`");
    edit.set_column("total", "numeric(10, 2)");
    let confirmation = edit.confirmation(Engine::Postgres);
    assert_eq!(
        confirmation.expect("PostgreSQL adds columns").script(),
        "alter table s.t add column total numeric(10, 2);"
    );
    assert_eq!(edit.cancel().lost.len(), 1);
}

#[test]
fn an_updated_table_stays_where_it_was_moved() {
    let mut built = changed(&[Change::Move("a", 3, 2)]);
    let details = TableDetails {
        columns: vec![column("id"), column("more")],
        ..TableDetails::default()
    };
    built.update(Described::table("a", details));
    assert_eq!(built.nodes()[0].columns.len(), 2);
    assert_eq!(
        positions(&built),
        positions(&changed(&[Change::Move("a", 3, 2)]))
    );
    assert_eq!(
        built.close(None),
        asks(vec![Loss::MovedNode("a".to_owned())])
    );
}

#[test]
fn a_note_is_edited_moved_and_removed() {
    let mut built = changed(&[Change::Note("first"), Change::Note("second")]);
    let to = Position { column: 4, row: 2 };
    built.edit_note(1, "other");
    built.move_note(1, to);
    // There is no such note.
    built.edit_note(2, "x");
    built.move_note(2, to);
    built.remove_note(2);
    let note = |text: &str, position| Note {
        text: text.to_owned(),
        position,
    };
    let below = Position { column: 0, row: 1 };
    assert_eq!(built.notes(), [note("first", below), note("other", to)]);
    assert_eq!(
        built.close(None),
        asks(vec![
            Loss::Note("first".to_owned()),
            Loss::Note("other".to_owned())
        ])
    );
    built.remove_note(0);
    assert_eq!(built.notes(), [note("other", to)]);
    built.remove_note(0);
    assert_eq!(built.close(None), DiagramCloseOutcome::Closed);
}
