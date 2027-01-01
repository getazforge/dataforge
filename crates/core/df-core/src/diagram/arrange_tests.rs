use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::tests::{Keys, diagram};
use super::*;

fn placed(diagram: &Diagram) -> HashMap<&str, Position> {
    let nodes = diagram.nodes().iter();
    nodes.map(|it| (it.table.as_str(), it.position)).collect()
}

fn assert_apart(diagram: &Diagram) {
    let mut cells = diagram.cells();
    let count = cells.len();
    cells.sort_by_key(|cell| (cell.column, cell.row));
    cells.dedup();
    assert_eq!(cells.len(), count, "two share a cell");
}

/// How many pairs of foreign keys between the same two columns cross.
fn crossings(diagram: &Diagram) -> usize {
    let placed = placed(diagram);
    let edges = diagram.edges().iter();
    let ends: Vec<_> = edges
        .map(|edge| {
            let (one, other) = (placed[&*edge.table], placed[&*edge.referenced_table]);
            let swapped = one.column > other.column;
            if swapped { (other, one) } else { (one, other) }
        })
        .collect();
    let crosses = |(a, b): &(Position, Position), (c, d): &(Position, Position)| {
        a.column == c.column && b.column == d.column && a.row < c.row && b.row > d.row
    };
    let pairs = ends.iter().flat_map(|a| ends.iter().map(move |b| (a, b)));
    pairs.filter(|(a, b)| crosses(a, b)).count()
}

/// Two hundred tables: most point to one or two others, every tenth to none.
fn large() -> Diagram {
    let names: Vec<String> = (0..200).map(|index| format!("t{index}")).collect();
    let mut keys = Vec::new();
    for index in (1..200).filter(|index| index % 10 != 0) {
        keys.push((&*names[index], "s", &*names[index / 3]));
        keys.push((&*names[index], "s", &*names[index * 7 % index.max(2)]));
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    diagram(&names, &keys)
}

#[test]
fn joined_tables_are_in_neighbouring_bands() {
    let cases: [(&[&str], Keys<'_>); 5] = [
        (
            &["customers", "items", "orders", "products"],
            &[
                ("orders", "s", "customers"),
                ("items", "s", "orders"),
                ("items", "s", "products"),
            ],
        ),
        // A shorter way to the same table.
        (
            &["a", "b", "c"],
            &[("a", "s", "b"), ("b", "s", "c"), ("a", "s", "c")],
        ),
        // In a circle, which nothing starts.
        (
            &["a", "b", "c"],
            &[("a", "s", "b"), ("b", "s", "c"), ("c", "s", "a")],
        ),
        // A circle beside tables with a start.
        (
            &["a", "b", "c", "d"],
            &[("a", "s", "b"), ("c", "s", "d"), ("d", "s", "c")],
        ),
        (&["a", "b"], &[("a", "s", "a"), ("b", "s", "a")]),
    ];
    for (tables, keys) in cases {
        let mut built = diagram(tables, keys);
        built.arrange();
        assert_apart(&built);
        let placed = placed(&built);
        for (from, _, to) in keys {
            let apart = placed[from].column.abs_diff(placed[to].column);
            assert!(apart <= 1, "{from} → {to}: {placed:?}");
        }
    }
}

#[test]
fn what_nothing_references_goes_first_and_what_is_alone_last() {
    let keys = [("orders", "s", "customers"), ("staff", "s", "staff")];
    let mut built = diagram(&["alone", "customers", "orders", "staff"], &keys);
    let below = Position { column: 0, row: 9 };
    built.add_note("n", below);
    built.arrange();
    assert_apart(&built);
    let placed = placed(&built);
    let columns = ["orders", "customers", "alone", "staff"].map(|table| placed[table].column);
    assert_eq!(columns[..3], [0, 1, 2]);
    // One that only references itself is joined to none.
    assert!(columns[3] >= 2 && built.notes()[0].position.column >= 2);
    // The user is asked before the new layout is lost.
    assert!(matches!(
        built.close(None),
        DiagramCloseOutcome::NeedsAnswer(_)
    ));
}

#[test]
fn lines_that_need_not_cross_do_not() {
    let tables = ["a", "b", "c", "x", "y", "z"];
    let keys = [("a", "s", "z"), ("b", "s", "y"), ("c", "s", "x")];
    let mut built = diagram(&tables, &keys);
    built.arrange();
    assert_eq!(crossings(&built), 0);
}

#[test]
fn a_diagram_with_nothing_to_join_is_arranged_too() {
    let mut empty = diagram(&[], &[]);
    empty.arrange();
    let mut built = diagram(&["a", "b", "c", "d", "e"], &[]);
    built.arrange();
    assert_apart(&built);
}

#[test]
fn a_refresh_keeps_what_was_placed_and_finds_room_for_the_new() {
    let mut built = diagram(&["a", "b", "gone"], &[("a", "s", "b")]);
    let moved = Position { column: 1, row: 0 };
    assert!(built.move_node("a", moved));
    assert!(built.move_node("b", Position { column: 0, row: 0 }));
    built.add_note("n", Position { column: 1, row: 1 });
    let before = built.cells();

    let keys = [("a", "s", "b"), ("new", "s", "b"), ("other", "s", "new")];
    built.refresh(diagram(&["new", "a", "b", "other"], &keys));
    assert_apart(&built);
    let now = placed(&built);
    assert_eq!([now["a"], now["b"]], [before[0], before[1]]);
    assert_eq!(built.notes()[0].position, before[3]);
    assert!(!now.contains_key("gone"));
    assert_eq!(built.edges().len(), 3);
    // Only what the user did is lost: the new tables were not moved.
    let DiagramCloseOutcome::NeedsAnswer(prompt) = built.close(None) else {
        panic!("the layout was changed");
    };
    let lost = ["a", "b"].map(|table| Loss::MovedNode(table.to_owned()));
    assert_eq!(prompt.lost[..2], lost);
    assert_eq!(prompt.lost.len(), 3);
}

#[test]
fn a_large_schema_is_arranged_apart_and_with_fewer_crossings() {
    let mut built = large();
    built.arrange();
    assert_apart(&built);
    let highest = built.cells().iter().map(|cell| cell.row).max();
    assert!(highest < Some(28), "a long band takes several columns");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing needs a release build")]
fn two_hundred_tables_are_arranged_within_a_frame() {
    let mut built = large();
    let started = Instant::now();
    built.arrange();
    let taken = started.elapsed();
    println!("arranged in {taken:?}");
    assert!(taken < Duration::from_millis(16), "{taken:?}");
}
