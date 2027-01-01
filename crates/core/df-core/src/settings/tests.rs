use std::fs;
use std::path::PathBuf;

use super::*;

fn on() -> Settings {
    Settings {
        open_results_in_new_tab: true,
        ..Settings::default()
    }
}

/// Every setting at another value than its default.
fn changed() -> Settings {
    Settings {
        theme: ThemeChoice::Light,
        ui_font: "Inter".into(),
        ui_font_size: 16,
        density: Density::Compact,
        editor_font: "Fira Code".into(),
        editor_font_size: 15,
        soft_wrap: false,
        line_numbers: false,
        indent_with_tabs: true,
        complete_while_typing: false,
        close_pairs: false,
        highlight_statement: true,
        keyword_case: KeywordCase::Upper,
        column_breaks: ColumnBreaks::BeforeComma,
        break_conditions: true,
        indent_subqueries: true,
        indent_size: 2,
        page_size: 500,
        max_cell_bytes: 64,
        null_text: "∅".into(),
        date_format: DateFormat::DayFirst,
        number_format: NumberFormat::Comma,
        grid_font: "Hack".into(),
        grid_font_size: 11,
        zebra_rows: true,
        csv_formats: vec![CsvFormat {
            name: "Mine".into(),
            separator: '\t',
            quote: '\'',
            header: false,
            null_text: "\\N".into(),
        }],
        open_results_in_new_tab: true,
        keymap_scheme: Scheme::Desktop,
        shortcuts: [("execute".into(), None)].into(),
    }
}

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

    for settings in [changed(), Settings::default()] {
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
    }
}

#[test]
fn unknown_keys_are_ignored_and_missing_ones_take_their_default() {
    let folder = Folder::new("keys");
    let store = SettingsStore::new(&folder.0);

    folder.write(r#"{"open_results_in_new_tab": true, "from_a_newer_version": [1]}"#);
    assert_eq!(store.load().unwrap(), on());
    folder.write("{}");
    assert_eq!(store.load().unwrap(), Settings::default());
}

#[test]
fn saving_keeps_the_keys_it_does_not_know() {
    let folder = Folder::new("unknown-kept");
    let store = SettingsStore::new(&folder.0);
    folder.write(r#"{"open_results_in_new_tab": false, "from_a_newer_version": [1]}"#);

    store.save(&on()).unwrap();

    let file: Value = serde_json::from_slice(&fs::read(folder.file()).unwrap()).unwrap();
    assert_eq!(file["open_results_in_new_tab"], true);
    assert_eq!(file["from_a_newer_version"], serde_json::json!([1]));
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
        r#"{"theme": "sepia"}"#,
        r#"{"csv_formats": [{"name": "a", "separator": ";", "quote": ";", "header": true, "null_text": ""}]}"#,
    ] {
        folder.write(damaged);
        assert!(
            matches!(store.load(), Err(SettingsError::Parse { .. })),
            "{damaged}"
        );
        assert!(store.save(&on()).is_err(), "{damaged}");
        assert_eq!(fs::read_to_string(folder.file()).unwrap(), damaged);
    }
}

#[test]
fn a_number_out_of_its_range_is_brought_into_it() {
    let folder = Folder::new("range");
    folder.write(r#"{"ui_font_size": 0, "page_size": 4000000000}"#);

    let loaded = SettingsStore::new(&folder.0).load().unwrap();

    assert_eq!((loaded.ui_font_size, loaded.page_size), (10, 10_000));
}

#[test]
fn the_table_describes_what_the_file_holds() {
    let held = Settings::default().to_map();
    let others = changed().to_map();

    assert_eq!(settings().len(), held.len());
    for setting in settings() {
        assert!(setting.kind.takes(&held[setting.key]), "{}", setting.key);

        // Each one is set by its key alone, and set back.
        let mut settings = Settings::default();
        let other = &others[setting.key];
        assert_ne!(other, &held[setting.key], "{}", setting.key);
        settings.set(setting.key, other.clone()).unwrap();
        assert_eq!(settings.value(setting.key).as_ref(), Some(other));
        settings
            .set(setting.key, held[setting.key].clone())
            .unwrap();
        assert_eq!(settings, Settings::default());
    }
}

#[test]
fn every_choice_in_the_table_is_taken() {
    for setting in settings() {
        let Kind::Choice(choices) = setting.kind else {
            continue;
        };
        for (name, _) in choices {
            let mut settings = Settings::default();
            assert_eq!(settings.set(setting.key, *name), Ok(()), "{name}");
        }
    }
}

#[test]
fn a_value_a_setting_does_not_take_changes_nothing() {
    let mut settings = changed();
    let two = serde_json::to_value([&settings.csv_formats[0]; 2]).unwrap();

    assert_eq!(
        settings.set("page_size", 0),
        Err(InvalidSetting::OutOfRange(1, 10_000))
    );
    assert_eq!(
        settings.set("theme", "sepia"),
        Err(InvalidSetting::Value("theme"))
    );
    assert!(matches!(
        settings.set("csv_formats", two),
        Err(InvalidSetting::CsvFormat(CsvFormatError::NameTaken(_)))
    ));
    assert_eq!(
        settings.set("nope", true),
        Err(InvalidSetting::Unknown("nope".into()))
    );
    assert_eq!(settings, changed());
}
