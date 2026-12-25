use std::fs;
use std::path::PathBuf;

use super::*;

/// A configuration directory that removes itself.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("df-workspace-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self(directory)
    }

    /// A store as a fresh process would open it.
    fn open(&self) -> WorkspaceStore {
        WorkspaceStore::new(&self.0)
    }

    fn files(&self) -> Vec<String> {
        fs::read_dir(self.0.join("projects"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tab(data_source: &str, text: &str, line: usize, column: usize) -> SavedTab {
    SavedTab {
        data_source: data_source.to_owned(),
        text: text.to_owned(),
        caret: Caret { line, column },
    }
}

#[test]
fn tabs_come_back_in_order_with_their_text() {
    let folder = Folder::new("round-trip");
    let tabs = [
        tab("pg-a", "select 1;\nselect 2;\n", 2, 5),
        tab("Producción", "-- año \"ñ\" 漢字 🦀\r\n\tselect '\\';", 1, 9),
        tab("pg-a", "", 1, 1),
    ];

    folder.open().save("shop", &tabs).unwrap();

    assert_eq!(folder.open().load("shop").unwrap(), tabs);
}

#[test]
fn a_project_never_saved_has_no_tabs() {
    let folder = Folder::new("missing");

    assert_eq!(folder.open().load("shop").unwrap(), []);
    assert!(!folder.0.exists());
}

#[test]
fn a_project_saved_without_tabs_is_told_from_one_never_saved() {
    let folder = Folder::new("saved-empty");
    let store = folder.open();
    assert!(!store.is_saved("shop"));

    store.save("shop", &[]).unwrap();

    assert!(store.is_saved("shop"));
}

#[test]
fn saving_again_replaces_the_file() {
    let folder = Folder::new("replace");
    let store = folder.open();
    store
        .save("shop", &[tab("pg-a", "select 1", 1, 1)])
        .unwrap();

    store
        .save("shop", &[tab("pg-b", "select 2", 1, 2)])
        .unwrap();

    assert_eq!(store.load("shop").unwrap(), [tab("pg-b", "select 2", 1, 2)]);
    assert_eq!(folder.files(), ["shop.json"]);
}

#[test]
fn a_project_name_stays_inside_the_projects_folder() {
    let folder = Folder::new("names");

    folder.open().save("../Shop", &[]).unwrap();

    assert_eq!(folder.files(), ["%2e%2e%2f%53hop.json"]);
}

#[test]
fn a_corrupt_file_is_reported_and_kept() {
    let folder = Folder::new("corrupt");
    let path = folder.0.join("projects/shop.json");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(&path, "{\"tabs\": [").unwrap();
    let store = folder.open();

    let loaded = store.load("shop");
    let saved = store.save("shop", &[]);

    assert!(
        matches!(loaded, Err(WorkspaceError::Parse { .. })),
        "{loaded:?}"
    );
    assert!(
        matches!(saved, Err(WorkspaceError::Parse { .. })),
        "{saved:?}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"tabs\": [");
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let folder = Folder::new("unreadable");
    fs::create_dir_all(folder.0.join("projects/shop.json")).unwrap();

    let loaded = folder.open().load("shop");

    assert!(
        matches!(loaded, Err(WorkspaceError::Io { .. })),
        "{loaded:?}"
    );
}
