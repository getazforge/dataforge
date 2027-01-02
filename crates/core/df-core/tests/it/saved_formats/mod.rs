//! What a published version wrote to disk opens in this one (`CLAUDE.md`, section 7).
//! Each folder of `fixtures` named in `VERSIONS` is a configuration folder written by the
//! code of that tag, holding the values of the modules below. A fixture is never edited: a
//! file that no longer loads calls for a change in its reader.

mod profiles;
mod project;
mod settings;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use df_core::connection::ProfileStore;
use df_core::connection_form::DataSourceEditor;
use df_core::keymap::{Action, Chord, Key, Keymap, Shortcut};
use df_core::settings::SettingsStore;
use df_core::workspace::{LayoutStore, QueryFile, QueryFileStore, SavedSplit, WorkspaceStore};
use df_driver_api::SslMode;
use forge_secrets::MemoryStore;
use serde_json::Value;

const VERSIONS: [&str; 3] = ["v0.1.0", "v0.1.1", "v0.1.2"];

/// A copy of a fixture to load and save over, removed when dropped. The second path is the
/// fixture itself.
struct Folder(PathBuf, PathBuf);

impl Folder {
    fn new(version: &str, test: &str) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(version);
        let name = format!("df-saved-{}-{test}", std::process::id());
        let path = std::env::temp_dir().join(name);
        for (file, content) in files(&fixture) {
            let copy = path.join(file);
            fs::create_dir_all(copy.parent().expect("in a folder")).expect("a folder");
            fs::write(copy, content).expect("a copy");
        }
        Self(path, fixture)
    }

    /// Fails unless every file of the fixture still holds all it held.
    fn assert_kept(&self) {
        for (file, before) in files(&self.1) {
            let after = fs::read(self.0.join(&file)).expect("still there");
            if file.extension().is_some_and(|ending| ending == "json") {
                let json = |bytes: &[u8]| serde_json::from_slice(bytes).expect("JSON");
                assert_holds(&json(&after), &json(&before), &file.display().to_string());
            } else {
                assert_eq!(after, before, "{}", file.display());
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file under `root`, by its path inside it.
fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let inside = path.strip_prefix(root).expect("under the root").to_owned();
                found.push((inside, fs::read(path).expect("a file")));
            }
        }
    }
    found
}

/// `after` may have members that `before` lacks, such as those of a later version.
fn assert_holds(after: &Value, before: &Value, at: &str) {
    match (after, before) {
        (Value::Object(after), Value::Object(before)) => {
            for (key, value) in before {
                let at = format!("{at}: {key}");
                let kept = after.get(key).unwrap_or_else(|| panic!("{at} is gone"));
                assert_holds(kept, value, &at);
            }
        }
        (Value::Array(after), Value::Array(before)) => {
            assert_eq!(after.len(), before.len(), "{at}");
            for (after, before) in after.iter().zip(before) {
                assert_holds(after, before, at);
            }
        }
        _ => assert_eq!(after, before, "{at}"),
    }
}

#[test]
fn settings() {
    for version in VERSIONS {
        let folder = Folder::new(version, "settings");
        let store = SettingsStore::new(&folder.0);
        let loaded = store.load().expect("settings");
        assert_eq!(loaded, settings::settings());

        store.save(&loaded).expect("saved");
        assert_eq!(store.load().expect("settings"), loaded);
        folder.assert_kept();

        // The keys, which came later, are added to what the file holds.
        let mut changed = loaded;
        let keys = Shortcut::parse("Ctrl+K Ctrl+E");
        changed.set_shortcut(Action::Execute, keys, None);
        store.save(&changed).expect("saved");
        let loaded = store.load().expect("settings");
        assert_eq!(loaded, changed);
        assert_eq!(loaded.keymap(None).shortcut(Action::Execute), keys);
        folder.assert_kept();
    }
}

/// `keys-v0.1.3` holds a keymap as that version wrote it, on macOS (`Cmd`) or elsewhere
/// (`Ctrl`). `keys-control` holds the word for the Control key of macOS, which came later.
#[test]
fn keymaps() {
    let execute = Shortcut::parse("Ctrl+K Ctrl+E");
    let default = Keymap::base().shortcut(Action::Complete);
    let control = match cfg!(target_os = "macos") {
        true => Chord::control(Key::Char('J')).into(),
        // The one entry this system cannot press: the scheme's keys stand in for it.
        false => default.expect("completion has keys"),
    };
    let command = Chord::ctrl(Key::Char('J')).into();
    for (fixture, complete) in [("keys-v0.1.3", command), ("keys-control", control)] {
        let folder = Folder::new(fixture, "keymap");
        let store = SettingsStore::new(&folder.0);
        let loaded = store.load().expect("settings");

        let keymap = loaded.keymap(None);
        assert_eq!(
            keymap.shortcut(Action::Complete),
            Some(complete),
            "{fixture}"
        );
        assert_eq!(keymap.shortcut(Action::Execute), execute, "{fixture}");
        assert_eq!(keymap.shortcut(Action::Refresh), None, "{fixture}");

        store.save(&loaded).expect("saved");
        folder.assert_kept();
    }
}

fn profile_store(folder: &Folder) -> ProfileStore {
    ProfileStore::in_config_dir(&folder.0, Arc::new(MemoryStore::default()))
}

#[test]
fn profiles() {
    for version in VERSIONS {
        let folder = Folder::new(version, "profiles");
        let store = profile_store(&folder);
        let expected = profiles::profiles();
        assert_eq!(store.load_listed().expect("profiles"), expected);

        for (saved, _) in &expected {
            store.save(saved, None).expect("saved");
        }
        assert_eq!(store.load_listed().expect("profiles"), expected);
        folder.assert_kept();
    }
}

/// The certificate came after these versions, as one more member of the file.
#[test]
fn a_certificate_trusted_later_is_added_to_the_file() {
    for version in VERSIONS {
        let folder = Folder::new(version, "trusted");
        let store = profile_store(&folder);
        let mut expected = profiles::profiles();
        for (saved, _) in &mut expected {
            let config = &mut saved.profile.config;
            let name = config.name.clone();
            store.trust_certificate(&name, config, "PEM").expect("kept");
            config.trusted_certificate = Some("PEM".into());
        }
        assert_eq!(store.load_listed().expect("profiles"), expected);
        folder.assert_kept();
    }
}

#[test]
fn a_source_saved_with_ssl_off_stays_off_when_edited() {
    for version in VERSIONS {
        let folder = Folder::new(version, "ssl-off");
        let store = profile_store(&folder);
        let mut editor = DataSourceEditor::load(&store).expect("the editor");
        let (id, mut edited) = editor
            .sources()
            .find(|(_, saved)| saved.profile.config.name == "shop-legacy")
            .map(|(id, saved)| (id, saved.clone()))
            .expect("the source");

        edited.profile.config.host = "moved.example.test".into();
        editor.edit(id, edited).expect("edited");
        editor.apply(&store).expect("applied");

        let saved = store.load("shop-legacy").expect("saved").profile.config;
        assert_eq!(saved.host, "moved.example.test");
        assert_eq!(saved.ssl_mode, SslMode::Disable);
    }
}

/// The query files of the project, in the order of [`project::QUERIES`].
fn query_files(store: &QueryFileStore) -> Vec<QueryFile> {
    let folders = store.list().expect("query files");
    folders
        .into_iter()
        .flat_map(|folder| folder.files)
        .collect()
}

#[test]
fn query_files_and_their_dialects() {
    for version in VERSIONS {
        let folder = Folder::new(version, "queries");
        let store = QueryFileStore::new(&folder.0, project::PROJECT);
        let files = query_files(&store);
        assert_eq!(files.len(), project::QUERIES.len());

        for (file, (data_source, name, text, dialect)) in files.iter().zip(project::QUERIES) {
            assert_eq!(file.data_source(), data_source);
            assert_eq!(file.name(), name);
            assert_eq!(store.read(file).expect("text"), text);
            assert_eq!(store.dialect(file), dialect);

            store.overwrite(file, text).expect("saved");
            if let Some(dialect) = dialect {
                store.set_dialect(file, dialect).expect("saved");
            }
        }
        folder.assert_kept();
    }
}

#[test]
fn project() {
    for version in VERSIONS {
        let folder = Folder::new(version, "project");
        let store = WorkspaceStore::new(&folder.0);
        let name = project::PROJECT;
        let recent = store.recent_projects().expect("projects");
        assert_eq!(recent.iter().map(|p| &p.name).collect::<Vec<_>>(), [name]);

        let file = query_files(&QueryFileStore::new(&folder.0, name)).pop();
        let tabs = project::tabs(file.expect("a query file"));
        let check = || {
            assert_eq!(store.load_tabs(name).expect("tabs"), tabs);
            // None of them was saved with two panes.
            assert_eq!(store.load_split(name).expect("split"), None);
            assert_eq!(
                store.load_docks(name).expect("docks"),
                Some(project::docks())
            );
            assert_eq!(
                store.load_history(name).expect("history"),
                project::history()
            );
            assert_eq!(
                store
                    .load_local_history(name, project::CONSOLE)
                    .expect("revisions"),
                project::local_history()
            );
            for (table, columns) in project::columns() {
                assert_eq!(store.load_columns(name, &table).expect("columns"), columns);
            }
            for (data_source, hidden) in project::hidden_schemas() {
                let loaded = store.load_hidden_schemas(name, data_source);
                assert_eq!(loaded.expect("hidden schemas"), hidden);
            }
            assert_eq!(
                store
                    .load_explorer_layout(name)
                    .expect("folders and bookmarks"),
                project::explorer()
            );
            assert_eq!(
                store.load_export(name).expect("export choice"),
                project::export(version)
            );
        };
        check();

        let history = project::history();
        store
            .save_open(name, &tabs, None, Some(project::docks()), Some(&history))
            .expect("saved");
        store
            .save_local_history(name, project::CONSOLE, &project::local_history())
            .expect("saved");
        for (table, columns) in project::columns() {
            store.save_columns(name, &table, columns).expect("saved");
        }
        for (data_source, hidden) in project::hidden_schemas() {
            store
                .save_hidden_schemas(name, data_source, &hidden)
                .expect("saved");
        }
        store
            .save_explorer_layout(name, &project::explorer())
            .expect("saved");
        if let Some(choice) = project::export(version) {
            store.save_export(name, &choice).expect("saved");
        }
        check();
        folder.assert_kept();

        // The panes, which came later, are added to what the file holds.
        let split = SavedSplit {
            down: false,
            panes: [vec![0, 1], vec![1, 2]],
        };
        store
            .save_open(name, &tabs, Some(split.clone()), None, None)
            .expect("saved");
        assert_eq!(store.load_split(name).expect("split"), Some(split));
        assert_eq!(store.load_tabs(name).expect("tabs"), tabs);
        folder.assert_kept();
    }
}

#[test]
fn named_layouts() {
    for version in VERSIONS {
        let folder = Folder::new(version, "layouts");
        let store = LayoutStore::new(&folder.0);
        let check = || {
            let listed = store.list().expect("layouts");
            let names: Vec<_> = listed
                .iter()
                .map(|l| (l.name.as_str(), l.current))
                .collect();
            assert_eq!(names, [("Wide", false), ("Focus", true)]);
            for (name, docks) in project::layouts() {
                assert_eq!(store.restore(name).expect("docks"), docks);
            }
        };
        check();

        for (name, docks) in project::layouts() {
            store.save_changes(name, docks).expect("saved");
        }
        check();
        folder.assert_kept();
    }
}
