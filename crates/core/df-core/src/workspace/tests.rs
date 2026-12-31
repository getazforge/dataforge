use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use df_driver_api::{Engine, ExecOutcome, RowSet};

use super::*;
use crate::{CoreError, StatementResult};

mod columns;
mod explorer_layout;
mod export_choice;
mod local_history;
mod recent;
mod windows;

/// A configuration directory that removes itself.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("df-workspace-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self(directory)
    }

    /// A store as a fresh process would open it.
    pub(super) fn open(&self) -> WorkspaceStore {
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

fn entry(sql: &str, outcome: Result<ExecOutcome, CoreError>) -> HistoryEntry {
    let result = StatementResult {
        sql: sql.to_owned(),
        span: 0..sql.len(),
        line: 1,
        outcome,
        started_at: UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789),
        elapsed: Duration::from_micros(1_500),
        notices: Vec::new(),
    };
    HistoryEntry::new("pg-a", Engine::Postgres, &result)
}

fn history(statements: &[&str]) -> QueryHistory {
    let mut history = QueryHistory::default();
    for sql in statements {
        history.push(entry(sql, Ok(ExecOutcome::Command { rows_affected: 1 })));
    }
    history
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_what_is_saved() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new("private");
    folder.open().save("p", &[]).unwrap();
    let query = QueryFileStore::new(&folder.0, "p").create("a").unwrap();
    let query = QueryFileStore::new(&folder.0, "p").path(&query).unwrap();

    let mut left = vec![folder.0.clone()];
    let mut files = Vec::new();
    while let Some(path) = left.pop() {
        let found = fs::metadata(&path).unwrap();
        let mode = found.permissions().mode() & 0o777;
        if found.is_dir() {
            assert_eq!(mode, 0o700, "{}", path.display());
            let inside = fs::read_dir(&path).unwrap();
            left.extend(inside.map(|entry| entry.unwrap().path()));
        } else {
            assert_eq!(mode, 0o600, "{}", path.display());
            files.push(path);
        }
    }
    assert!(files.contains(&query));
    assert_eq!(files.len(), 2);
}

#[test]
fn an_entry_keeps_how_the_run_ended() {
    let rows = RowSet {
        rows: vec![vec![None]; 2],
        has_more: true,
        ..RowSet::default()
    };

    let read = entry("select 1", Ok(ExecOutcome::Rows(rows)));
    let changed = entry(
        "delete from t",
        Ok(ExecOutcome::Command { rows_affected: 3 }),
    );
    let failed = entry("selec", Err(CoreError::TransactionFailed));

    let succeeded = |rows, has_more| HistoryOutcome::Succeeded { rows, has_more };
    assert_eq!(read.outcome, succeeded(2, true));
    assert_eq!(changed.outcome, succeeded(3, false));
    assert_eq!(failed.outcome, HistoryOutcome::Failed);
}

#[test]
fn search_ignores_case_and_keeps_run_order() {
    let history = history(&["SELECT Año", "select 2", "select año from t"]);

    let found: Vec<&str> = history.search("AÑO").iter().map(|e| &*e.sql).collect();

    assert_eq!(found, ["SELECT Año", "select año from t"]);
}

#[test]
fn the_history_comes_back_and_neither_save_loses_the_other() {
    let folder = Folder::new("history");
    let tabs = [tab("pg-a", "select 1", 1, 1)];
    let history = history(&["select 1", "select 2", "select 1"]);
    let store = folder.open();

    store.save("shop", &tabs).unwrap();
    store.save_history("shop", &history).unwrap();

    assert_eq!(folder.open().load("shop").unwrap(), tabs);
    assert_eq!(folder.open().load_history("shop").unwrap(), history);

    store.save("shop", &[]).unwrap();

    assert_eq!(folder.open().load_history("shop").unwrap(), history);
}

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
fn a_file_from_before_the_history_loads_with_an_empty_one() {
    let folder = Folder::new("old-file");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(
        folder.0.join("projects/shop.json"),
        r#"{"tabs": [{"data_source": "pg-a", "text": "select 1", "line": 1, "column": 1}]}"#,
    )
    .unwrap();

    assert_eq!(folder.open().load_history("shop").unwrap().entries(), []);
    assert!(
        folder
            .open()
            .load_hidden_schemas("shop", "pg-a")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        folder.open().load("shop").unwrap(),
        [tab("pg-a", "select 1", 1, 1)]
    );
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
fn each_data_source_keeps_its_own_hidden_schemas() {
    let folder = Folder::new("hidden-schemas");
    let hidden = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    let store = folder.open();
    store
        .save("shop", &[tab("pg-a", "select 1", 1, 1)])
        .unwrap();
    store
        .save_hidden_schemas("shop", "pg-a", &hidden(&["audit", "Año 1"]))
        .unwrap();
    store
        .save_hidden_schemas("shop", "pg-b", &hidden(&["perf"]))
        .unwrap();
    store
        .save_hidden_schemas("shop", "pg-b", &hidden(&[]))
        .unwrap();

    let load = |source| folder.open().load_hidden_schemas("shop", source).unwrap();
    assert_eq!(load("pg-a"), hidden(&["audit", "Año 1"]));
    assert_eq!(load("pg-b"), hidden(&[]));
    assert_eq!(load("never"), hidden(&[]));
    assert_eq!(folder.open().load("shop").unwrap().len(), 1);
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
    let history_saved = store.save_history("shop", &QueryHistory::default());

    assert!(
        matches!(loaded, Err(WorkspaceError::Parse { .. })),
        "{loaded:?}"
    );
    assert!(
        matches!(saved, Err(WorkspaceError::Parse { .. })),
        "{saved:?}"
    );
    assert!(
        matches!(history_saved, Err(WorkspaceError::Parse { .. })),
        "{history_saved:?}"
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

#[test]
fn a_tab_keeps_its_query_file_and_one_from_before_them_has_none() {
    let folder = Folder::new("tab-files");
    let store = folder.open();
    let file = QueryFileStore::new(&folder.0, "shop")
        .create("pg-a")
        .unwrap();
    let plain = tab("pg-a", "select 1", 1, 1);
    let tabs = [
        OpenTab {
            tab: tab("pg-a", "select 2", 1, 9),
            file: Some(file),
            dialect: Some(df_sql::Dialect::MySql),
        },
        plain.clone().into(),
    ];

    store.save_tabs("shop", &tabs).unwrap();
    assert_eq!(folder.open().load_tabs("shop").unwrap(), tabs);

    // What an older version wrote has no `file` key.
    store.save("old", std::slice::from_ref(&plain)).unwrap();
    let written = fs::read_to_string(folder.0.join("projects/old.json")).unwrap();
    assert!(!written.contains("file"), "{written}");
    assert!(!written.contains("dialect"), "{written}");
    assert_eq!(folder.open().load_tabs("old").unwrap(), [plain.into()]);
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

#[test]
fn what_is_open_is_saved_at_once_and_what_is_not_given_is_kept() {
    let folder = Folder::new("save-open");
    let store = folder.open();
    let mut history = QueryHistory::default();
    history.push(entry(
        "select 1",
        Ok(ExecOutcome::Command { rows_affected: 0 }),
    ));
    let tabs = |text| [OpenTab::from(tab("a", text, 1, 1))];

    store
        .save_open("shop", &tabs("one"), None, Some(&history))
        .unwrap();
    store.save_open("shop", &tabs("two"), None, None).unwrap();

    assert_eq!(folder.open().load_tabs("shop").unwrap(), tabs("two"));
    assert_eq!(folder.open().load_history("shop").unwrap(), history);
    assert_eq!(folder.files(), ["shop.json"]);
}

#[test]
fn saves_from_two_threads_keep_each_others_parts() {
    let folder = Folder::new("two-threads");
    let hidden = |n: usize| BTreeSet::from([n.to_string()]);
    std::thread::scope(|threads| {
        for source in ["a", "b"] {
            let store = folder.open();
            threads.spawn(move || {
                for n in 0..20 {
                    let saved =
                        store.save_hidden_schemas("shop", &format!("{source}{n}"), &hidden(n));
                    saved.unwrap();
                }
            });
        }
    });

    for source in ["a", "b"] {
        for n in 0..20 {
            let saved = folder
                .open()
                .load_hidden_schemas("shop", &format!("{source}{n}"));
            assert_eq!(saved.unwrap(), hidden(n));
        }
    }
}
