use df_driver_api::{ColumnInfo, ForeignKey, TableDetails};

use super::*;
use crate::schema::{Column, TableChange};

/// `(table, referenced schema, referenced table)` for each foreign key, named `fk0`, `fk1`…
type Keys<'a> = &'a [(&'a str, &'a str, &'a str)];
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

fn diagram(tables: &[&str], keys: Keys<'_>) -> Diagram {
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
            ((*table).to_owned(), details)
        })
        .collect();
    Diagram::new("s", described)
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
        let edit = Diagram::new("s", vec![("t".to_owned(), details)])
            .new_column("t")
            .expect("the diagram has `t`");
        let added = Column {
            name: expected.to_owned(),
            data_type: "integer".to_owned(),
            not_null: false,
        };
        assert_eq!(edit.changes(), [TableChange::AddColumn(added)]);
        assert_eq!(
            edit.confirmation().script(),
            format!("alter table s.t add column {expected} integer;")
        );
    }
}
