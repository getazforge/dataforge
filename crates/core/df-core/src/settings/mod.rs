//! The user's settings and the file that keeps them: `settings.json` in the
//! configuration folder.

mod registry;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::json_file;
pub use registry::{RESULTS_TOOLBAR, Setting, settings};

/// Every setting. One the file does not name has its default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// What a new console starts with; each console can then be switched on its own.
    pub open_results_in_new_tab: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            open_results_in_new_tab: registry::OPEN_RESULTS_IN_NEW_TAB.default,
        }
    }
}

impl Settings {
    /// Whether the setting the file names `key` is on; `None` for an unknown key.
    pub fn is_on(mut self, key: &str) -> Option<bool> {
        self.field(key).map(|on| *on)
    }

    /// Switches the setting the file names `key`; an unknown key changes nothing.
    pub fn set(&mut self, key: &str, on: bool) {
        if let Some(field) = self.field(key) {
            *field = on;
        }
    }

    fn field(&mut self, key: &str) -> Option<&mut bool> {
        (key == registry::OPEN_RESULTS_IN_NEW_TAB.key).then_some(&mut self.open_results_in_new_tab)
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
        let known = serde_json::to_value(settings).map_err(|error| self.io_error(error.into()))?;
        if let Value::Object(known) = known {
            file.extend(known);
        }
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
                let settings = serde_json::from_value(Value::Object(object.clone()))?;
                Ok((object, settings))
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
