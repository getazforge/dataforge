use std::fs;
use std::path::PathBuf;

use super::*;

const ON: Settings = Settings {
    open_results_in_new_tab: true,
};

/// A configuration folder that removes itself.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("df-core-settings-{}-{test}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&directory);
        Self(directory)
    }

    fn file(&self) -> PathBuf {
        self.0.join("settings.json")
    }

    fn write(&self, content: &str) {
        fs::create_dir_all(&self.0).unwrap();
        fs::write(self.file(), content).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_missing_file_gives_the_defaults_and_is_not_created() {
    let folder = Folder::new("missing");

    let loaded = SettingsStore::new(&folder.0).load().unwrap();

    assert!(!loaded.open_results_in_new_tab);
    assert!(!folder.file().exists());
}

#[test]
fn what_is_saved_loads_back() {
    let folder = Folder::new("round-trip");
    let store = SettingsStore::new(&folder.0);

    for settings in [ON, Settings::default()] {
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
    }
}

#[test]
fn unknown_keys_are_ignored_and_missing_ones_take_their_default() {
    let folder = Folder::new("keys");
    let store = SettingsStore::new(&folder.0);

    folder.write(r#"{"open_results_in_new_tab": true, "from_a_newer_version": [1]}"#);
    assert_eq!(store.load().unwrap(), ON);
    folder.write("{}");
    assert_eq!(store.load().unwrap(), Settings::default());
}

#[test]
fn a_damaged_file_is_reported_and_never_replaced() {
    let folder = Folder::new("damaged");
    let store = SettingsStore::new(&folder.0);

    for damaged in [
        "",
        "{",
        "[true]",
        "null",
        r#"{"open_results_in_new_tab": "yes"}"#,
    ] {
        folder.write(damaged);
        assert!(
            matches!(store.load(), Err(SettingsError::Parse { .. })),
            "{damaged}"
        );
        assert!(store.save(&ON).is_err(), "{damaged}");
        assert_eq!(fs::read_to_string(folder.file()).unwrap(), damaged);
    }
}

#[test]
fn the_table_describes_what_the_file_holds() {
    let file = serde_json::to_value(Settings::default()).unwrap();
    let held = file.as_object().unwrap();

    assert_eq!(settings().len(), held.len());
    for setting in settings() {
        assert_eq!(held[setting.key], setting.default, "{}", setting.key);
    }
}
