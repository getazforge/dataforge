use std::fs;

use super::{Folder, tab};
use crate::workspace::{SavedDock, SavedLayout};

fn docks(left: f32, bottom: f32) -> SavedLayout {
    let dock = |size, open| SavedDock { size, open };
    SavedLayout {
        left: dock(left, true),
        bottom: dock(bottom, false),
        right: None,
    }
}

#[test]
fn the_docks_come_back_and_neither_save_loses_the_other() {
    let folder = Folder::new("docks");
    let tabs = [tab("pg-a", "select 1", 1, 1)];
    let store = folder.open();

    store.save("shop", &tabs).unwrap();
    store.save_docks("shop", docks(251.5, 220.)).unwrap();

    assert_eq!(folder.open().load("shop").unwrap(), tabs);
    assert_eq!(
        folder.open().load_docks("shop").unwrap(),
        Some(docks(251.5, 220.))
    );

    store.save("shop", &[]).unwrap();

    assert_eq!(
        folder.open().load_docks("shop").unwrap(),
        Some(docks(251.5, 220.))
    );
}

#[test]
fn a_file_from_before_the_docks_keeps_its_tabs_and_has_none() {
    let folder = Folder::new("no-docks");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(
        folder.0.join("projects/shop.json"),
        r#"{"tabs": [{"data_source": "pg-a", "text": "select 1", "line": 1, "column": 1}], "history": []}"#,
    )
    .unwrap();

    assert_eq!(folder.open().load_docks("shop").unwrap(), None);
    assert_eq!(
        folder.open().load("shop").unwrap(),
        [tab("pg-a", "select 1", 1, 1)]
    );
}

#[test]
fn an_absurd_dock_size_is_brought_into_range() {
    let folder = Folder::new("absurd-docks");
    let store = folder.open();

    for (saved, loaded) in [(0., 100.), (-50., 100.), (1e30, 4000.)] {
        store.save_docks("shop", docks(saved, saved)).unwrap();

        assert_eq!(
            store.load_docks("shop").unwrap(),
            Some(docks(loaded, loaded))
        );
    }
}

#[test]
fn the_right_dock_comes_back_within_limits_and_is_absent_in_older_files() {
    let folder = Folder::new("right-dock");
    let store = folder.open();

    store.save_docks("shop", docks(250., 220.)).unwrap();
    assert_eq!(store.load_docks("shop").unwrap().unwrap().right, None);

    let layout = |size| SavedLayout {
        right: Some(SavedDock { size, open: true }),
        ..docks(250., 220.)
    };
    store.save_docks("shop", layout(5.)).unwrap();
    assert_eq!(store.load_docks("shop").unwrap(), Some(layout(100.)));
}
