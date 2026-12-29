//! The columns of a table: how they are laid out, saved and brought together with those
//! the server has.

use super::super::file;
use super::{Folder, tab};
use crate::workspace::{ColumnLayout, SavedColumn, TableKey};

const NAMES: [&str; 4] = ["a", "b", "c", "d"];

fn key(table: &str) -> TableKey {
    TableKey {
        data_source: "pg-a".into(),
        schema: "sales".into(),
        table: table.into(),
    }
}

fn shown<'a>(layout: &ColumnLayout, names: &[&'a str]) -> Vec<&'a str> {
    layout.shown().iter().map(|&ix| names[ix]).collect()
}

fn all(layout: &ColumnLayout) -> Vec<&'static str> {
    layout
        .columns()
        .map(|column| NAMES[column.source])
        .collect()
}

#[test]
fn a_moved_column_ends_up_where_it_was_dropped() {
    let mut layout = ColumnLayout::new(4);
    layout.move_to(0, 2);
    assert_eq!(shown(&layout, &NAMES), ["b", "c", "a", "d"]);
    layout.move_to(3, 0);
    assert_eq!(shown(&layout, &NAMES), ["d", "b", "c", "a"]);
    assert_eq!((layout.source(3), layout.position(0)), (Some(0), Some(3)));

    // Hidden columns in between do not count.
    layout.set_hidden(1, true);
    layout.move_to(0, 1);
    assert_eq!(shown(&layout, &NAMES), ["c", "d", "a"]);
    assert_eq!(layout.position(1), None);
    layout.move_to(0, 9);
    assert_eq!(shown(&layout, &NAMES), ["c", "d", "a"]);
}

#[test]
fn pinned_columns_come_first_and_go_back_when_unpinned() {
    let mut layout = ColumnLayout::new(4);
    layout.set_pinned(2, true);
    layout.set_pinned(1, true);
    assert_eq!(shown(&layout, &NAMES), ["b", "c", "a", "d"]);

    // One of each kind do not change places.
    layout.move_to(0, 3);
    assert_eq!(shown(&layout, &NAMES), ["b", "c", "a", "d"]);
    layout.move_to(0, 1);
    assert_eq!(shown(&layout, &NAMES), ["c", "b", "a", "d"]);

    layout.set_pinned(2, false);
    layout.set_pinned(1, false);
    assert_eq!(shown(&layout, &NAMES), ["a", "c", "b", "d"]);
}

#[test]
fn the_last_column_shown_is_never_hidden() {
    let mut layout = ColumnLayout::new(4);
    layout.show_only(2);
    layout.set_hidden(2, true);
    assert_eq!(shown(&layout, &NAMES), ["c"]);
    assert_eq!(all(&layout), NAMES);

    layout.show_only(9);
    assert_eq!(shown(&layout, &NAMES), ["c"]);
    layout.show_all();
    assert!(layout.is_default());
}

#[test]
fn a_layout_is_kept_by_name_over_the_servers_changes() {
    let mut layout = ColumnLayout::new(4);
    layout.move_to(3, 0);
    layout.set_hidden(1, true);
    layout.set_pinned(2, true);
    layout.set_width(0, 150.);
    let saved = layout.saved(&NAMES);
    assert_eq!(ColumnLayout::of(&saved, &NAMES), layout);

    // `d` is gone, `x` and `y` are new, and the others have moved.
    let names = ["x", "c", "b", "a", "y"];
    let merged = ColumnLayout::of(&saved, &names);

    assert_eq!(shown(&merged, &names), ["c", "a", "x", "y"]);
    assert_eq!(merged.column(3).unwrap().width, Some(150.));
    assert!(merged.column(2).unwrap().hidden);
}

#[test]
fn a_layout_whose_shown_columns_are_gone_shows_the_rest() {
    let mut layout = ColumnLayout::new(4);
    layout.show_only(3);

    let merged = ColumnLayout::of(&layout.saved(&NAMES), &["a", "b"]);

    assert_eq!(merged.shown(), [0, 1]);
}

#[test]
fn what_a_file_holds_twice_or_out_of_range_is_put_right() {
    let column = |width| SavedColumn {
        name: "b".into(),
        hidden: false,
        pinned: false,
        width: Some(width),
    };

    let merged = ColumnLayout::of(&[column(-5.), column(90.)], &["a", "b"]);

    assert_eq!(merged.shown(), [1, 0]);
    assert_eq!(merged.column(1).unwrap().width, Some(20.));
}

#[test]
fn each_table_keeps_its_columns_and_the_default_is_not_stored() {
    let folder = Folder::new("columns");
    let store = folder.open();
    let mut layout = ColumnLayout::new(4);
    layout.set_hidden(1, true);
    let saved = layout.saved(&NAMES);
    store
        .save("Shop", &[tab("pg-a", "select 1", 1, 1)])
        .unwrap();
    store
        .save_columns("Shop", &key("orders"), saved.clone())
        .unwrap();

    let reopened = folder.open();
    assert_eq!(
        reopened.load_columns("Shop", &key("orders")).unwrap(),
        saved
    );
    assert_eq!(reopened.load_columns("Shop", &key("items")).unwrap(), []);
    assert_eq!(reopened.load("Shop").unwrap().len(), 1);

    layout.show_all();
    store
        .save_columns("Shop", &key("orders"), layout.saved(&NAMES))
        .unwrap();
    let text = std::fs::read_to_string(file::path(&folder.0, "Shop")).unwrap();
    assert!(!text.contains("orders"), "{text}");
}

#[test]
fn a_file_from_before_the_columns_still_loads() {
    let folder = Folder::new("columns-old");
    let path = file::path(&folder.0, "Shop");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"tabs": []}"#).unwrap();

    assert_eq!(
        folder.open().load_columns("Shop", &key("orders")).unwrap(),
        []
    );
}
