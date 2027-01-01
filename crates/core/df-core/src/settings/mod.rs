//! The user's settings and the file that keeps them: `settings.json` in the
//! configuration folder.

mod registry;
mod shortcuts;
#[cfg(test)]
mod tests;
mod values;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use df_sql::format::{ColumnBreaks, KeywordCase, Style};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::csv_format::{self, CsvFormat, CsvFormatError};
use crate::json_file;
use crate::keymap::Scheme;
pub use registry::{
    APPEARANCE, CODE_STYLE, CSV_FORMATS, DATA_GRID, EDITOR, Kind, QUERY_EXECUTION, RESULTS_TOOLBAR,
    SHORTCUTS, Setting, settings,
};
use values::{ColumnBreaksShape, KeywordCaseShape};
pub use values::{DateFormat, Density, NumberFormat, ThemeChoice};

/// Every setting. One the file does not name has its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Empty for the system's.
    pub ui_font: String,
    /// In pixels, as every font size.
    pub ui_font_size: u32,
    pub density: Density,
    /// Empty for the platform's monospace font.
    pub editor_font: String,
    pub editor_font_size: u32,
    pub soft_wrap: bool,
    pub line_numbers: bool,
    /// Also how Reformat indents.
    pub indent_with_tabs: bool,
    /// Off, completion opens only with its shortcut.
    pub complete_while_typing: bool,
    /// Typing an opening bracket or quote also writes the closing one.
    pub close_pairs: bool,
    pub highlight_statement: bool,
    /// With `indent_with_tabs`, these are the [`Settings::code_style`].
    #[serde(with = "KeywordCaseShape")]
    pub keyword_case: KeywordCase,
    #[serde(with = "ColumnBreaksShape")]
    pub column_breaks: ColumnBreaks,
    pub break_conditions: bool,
    pub indent_subqueries: bool,
    pub indent_size: u32,
    /// Rows a table grid reads per page.
    pub page_size: u32,
    /// How much of a value a cell shows; copying and editing always take all of it.
    pub max_cell_bytes: u32,
    pub null_text: String,
    pub date_format: DateFormat,
    pub number_format: NumberFormat,
    /// Empty for the editor's.
    pub grid_font: String,
    pub grid_font_size: u32,
    pub zebra_rows: bool,
    /// The formats offered beside CSV and TSV to copy, export and import.
    pub csv_formats: Vec<CsvFormat>,
    /// What a new console starts with; each console can then be switched on its own.
    pub open_results_in_new_tab: bool,
    pub keymap_scheme: Scheme,
    /// What the user changed of the scheme: the keys of each action, by its id, or none.
    /// An action or keys this version does not know are kept, and do nothing.
    pub shortcuts: BTreeMap<String, Option<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        let style = Style::default();
        Self {
            theme: ThemeChoice::default(),
            ui_font: String::new(),
            ui_font_size: 14,
            density: Density::default(),
            editor_font: String::new(),
            editor_font_size: 13,
            soft_wrap: true,
            line_numbers: true,
            indent_with_tabs: false,
            complete_while_typing: true,
            close_pairs: true,
            highlight_statement: false,
            keyword_case: style.keyword_case,
            column_breaks: style.column_breaks,
            break_conditions: style.break_conditions,
            indent_subqueries: style.indent_subqueries,
            indent_size: 4,
            page_size: 200,
            max_cell_bytes: 1_024,
            null_text: "NULL".to_owned(),
            date_format: DateFormat::default(),
            number_format: NumberFormat::default(),
            grid_font: String::new(),
            grid_font_size: 13,
            zebra_rows: false,
            csv_formats: csv_format::defaults(),
            open_results_in_new_tab: false,
            keymap_scheme: Scheme::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

/// Why a setting does not take a value.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidSetting {
    #[error("there is no setting `{0}`")]
    Unknown(String),
    #[error("Between {0} and {1}")]
    OutOfRange(u32, u32),
    #[error("`{0}` does not take that value")]
    Value(&'static str),
    #[error(transparent)]
    CsvFormat(#[from] CsvFormatError),
}

impl Settings {
    /// How the editor's Reformat lays SQL out.
    pub fn code_style(&self) -> Style {
        Style {
            keyword_case: self.keyword_case,
            column_breaks: self.column_breaks,
            break_conditions: self.break_conditions,
            indent_subqueries: self.indent_subqueries,
            indent: self.indent_size as usize,
            indent_with_tabs: self.indent_with_tabs,
        }
    }

    /// What the setting the file names `key` holds; `None` for an unknown key.
    pub fn value(&self, key: &str) -> Option<Value> {
        self.to_map().remove(key)
    }

    /// Gives the setting the file names `key` another value, or changes nothing.
    pub fn set(&mut self, key: &str, value: impl Into<Value>) -> Result<(), InvalidSetting> {
        let unknown = || InvalidSetting::Unknown(key.to_owned());
        let setting = settings().iter().find(|setting| setting.key == key);
        let setting = setting.ok_or_else(unknown)?;
        let value = value.into();
        if !setting.kind.takes(&value) {
            return Err(match setting.kind {
                Kind::Number(min, max) => InvalidSetting::OutOfRange(min, max),
                _ => InvalidSetting::Value(setting.key),
            });
        }
        let mut map = self.to_map();
        map.insert(key.to_owned(), value);
        let changed: Self = serde_json::from_value(Value::Object(map))
            .map_err(|_| InvalidSetting::Value(setting.key))?;
        csv_format::check(&changed.csv_formats)?;
        *self = changed;
        Ok(())
    }

    fn to_map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(map)) => map,
            // A struct of plain values is always written as an object.
            _ => Map::new(),
        }
    }

    /// Brings every number typed into the file by hand into its range.
    fn clamped(mut self) -> Self {
        for setting in settings() {
            let Kind::Number(min, max) = setting.kind else {
                continue;
            };
            let number = self.value(setting.key).and_then(|value| value.as_u64());
            let clamped = number.map(|number| number.clamp(min.into(), max.into()));
            if let Some(clamped) = clamped.filter(|clamped| Some(*clamped) != number) {
                // It is in range now, so it is taken.
                let _ = self.set(setting.key, clamped);
            }
        }
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} is not a valid settings file: {source}", path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
}

/// The settings file of one configuration folder.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            path: directory.into().join("settings.json"),
        }
    }

    /// The saved settings, or the defaults when there is no file yet.
    pub fn load(&self) -> Result<Settings, SettingsError> {
        self.read().map(|(_, settings)| settings)
    }

    /// Writes `settings` over what the file holds, keeping the keys this version does
    /// not know. A file that cannot be loaded is left as it is and reported: replacing
    /// it would lose its content.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let (mut file, _) = self.read()?;
        file.extend(settings.to_map());
        json_file::replace(&self.path, &file).map_err(|source| self.io_error(source))
    }

    /// The file as it is, empty when there is none, and the settings it gives.
    fn read(&self) -> Result<(Map<String, Value>, Settings), SettingsError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok((Map::new(), Settings::default()));
            }
            Err(source) => return Err(self.io_error(source)),
        };
        // Read as an object first: serde would also fill the struct from an array.
        serde_json::from_slice::<Map<String, Value>>(&bytes)
            .and_then(|object| {
                let settings: Settings = serde_json::from_value(Value::Object(object.clone()))?;
                csv_format::check(&settings.csv_formats).map_err(serde::de::Error::custom)?;
                Ok((object, settings.clamped()))
            })
            .map_err(|source| SettingsError::Parse {
                path: self.path.clone(),
                source,
            })
    }

    fn io_error(&self, source: io::Error) -> SettingsError {
        SettingsError::Io {
            path: self.path.clone(),
            source,
        }
    }
}
