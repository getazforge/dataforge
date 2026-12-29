use std::fs;

use super::*;
use crate::workspace::SavedDock;
use crate::workspace::tests::Folder;

fn open(folder: &Folder) -> LayoutStore {
    LayoutStore::new(&folder.0)
}

fn docks(width: f32, open: bool) -> SavedLayout {
    SavedLayout {
        left: SavedDock { size: width, open },
        bottom: SavedDock {
            size: 250.,
            open: true,
        },
        right: None,
    }
}

/// Every listed name, the current one starred.
fn names(folder: &Folder) -> Vec<String> {
    open(folder)
        .list()
        .unwrap()
        .into_iter()
        .map(|layout| format!("{}{}", layout.name, if layout.current { "*" } else { "" }))
        .collect()
}

#[test]
fn new_layouts_are_listed_in_order_and_the_last_one_is_current() {
    let folder = Folder::new("layouts-new");
    assert_eq!(names(&folder), Vec::<String>::new());

    open(&folder).save_new("wide", docks(500., true)).unwrap();
    open(&folder).save_new("bare", docks(300., false)).unwrap();

    assert_eq!(names(&folder), ["wide", "bare*"]);
    assert_eq!(open(&folder).restore("wide").unwrap(), docks(500., true));
    assert!(folder.0.join("layouts.json").is_file());
}

#[test]
fn saving_changes_replaces_the_docks_and_keeps_the_current_one() {
    let folder = Folder::new("layouts-changes");
    open(&folder).save_new("wide", docks(500., true)).unwrap();
    open(&folder).save_new("bare", docks(300., false)).unwrap();

    open(&folder)
        .save_changes("wide", docks(640., true))
        .unwrap();

    assert_eq!(open(&folder).restore("wide").unwrap(), docks(640., true));
    assert_eq!(names(&folder), ["wide", "bare*"]);
}

#[test]
fn restoring_brings_sizes_into_range() {
    let folder = Folder::new("layouts-range");
    open(&folder).save_new("odd", docks(2., true)).unwrap();

    assert_eq!(open(&folder).restore("odd").unwrap(), docks(100., true));
}

#[test]
fn a_renamed_layout_keeps_its_place_and_stays_current() {
    let folder = Folder::new("layouts-rename");
    open(&folder).save_new("a", docks(200., true)).unwrap();
    open(&folder).save_new("b", docks(300., true)).unwrap();

    open(&folder).rename("b", "c").unwrap();
    open(&folder).rename("a", "d").unwrap();
    open(&folder).rename("d", "d").unwrap();

    assert_eq!(names(&folder), ["d", "c*"]);
    assert_eq!(open(&folder).restore("c").unwrap(), docks(300., true));
}

#[test]
fn deleting_the_current_layout_leaves_none_current() {
    let folder = Folder::new("layouts-delete");
    for name in ["a", "b", "c"] {
        open(&folder).save_new(name, docks(200., true)).unwrap();
    }

    open(&folder).delete("a").unwrap();
    assert_eq!(names(&folder), ["b", "c*"]);

    open(&folder).delete("c").unwrap();
    assert_eq!(names(&folder), ["b"]);
    let stored = fs::read_to_string(folder.0.join("layouts.json")).unwrap();
    assert!(!stored.contains(r#""c""#), "{stored}");
}

#[test]
fn a_refused_change_leaves_the_file_as_it_was() {
    let folder = Folder::new("layouts-refused");
    let store = open(&folder);
    store.save_new("a", docks(200., true)).unwrap();
    store.save_new("b", docks(300., true)).unwrap();
    let stored = || fs::read(folder.0.join("layouts.json")).unwrap();
    let before = stored();
    let other = docks(400., false);

    for empty in ["", "  "] {
        assert!(matches!(
            store.save_new(empty, other),
            Err(LayoutError::EmptyName)
        ));
        assert!(matches!(
            store.rename("a", empty),
            Err(LayoutError::EmptyName)
        ));
    }
    assert!(matches!(
        store.save_new("a", other),
        Err(LayoutError::DuplicateName(name)) if name == "a"
    ));
    assert!(matches!(
        store.rename("a", "b"),
        Err(LayoutError::DuplicateName(name)) if name == "b"
    ));
    for unknown in [
        store.save_changes("x", other),
        store.restore("x").map(drop),
        store.rename("x", "y"),
        store.delete("x"),
    ] {
        assert!(matches!(unknown, Err(LayoutError::UnknownName(name)) if name == "x"));
    }
    assert_eq!(stored(), before);
}

#[test]
fn a_damaged_file_is_reported_and_never_overwritten() {
    let folder = Folder::new("layouts-damaged");
    fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("layouts.json");
    let store = open(&folder);

    for damaged in ["{ \"layouts\": [", "{}"] {
        fs::write(&path, damaged).unwrap();
        let docks = docks(200., true);
        for result in [
            store.save_new("a", docks),
            store.save_changes("a", docks),
            store.list().map(drop),
            store.restore("a").map(drop),
            store.rename("a", "b"),
            store.delete("a"),
        ] {
            assert!(matches!(
                result,
                Err(LayoutError::File(WorkspaceError::Parse { .. }))
            ));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
    }
}

#[test]
fn a_file_that_cannot_be_read_or_written_is_reported() {
    let folder = Folder::new("layouts-io");
    fs::create_dir_all(folder.0.join("layouts.json")).unwrap();
    assert!(matches!(
        open(&folder).list(),
        Err(LayoutError::File(WorkspaceError::Io { .. }))
    ));

    // A file where the configuration folder should be.
    let taken = folder.0.join("taken");
    fs::write(&taken, "").unwrap();
    assert!(matches!(
        LayoutStore::new(&taken).save_new("a", docks(200., true)),
        Err(LayoutError::File(WorkspaceError::Io { .. }))
    ));
}
