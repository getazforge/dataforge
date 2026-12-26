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
pub use registry::{Setting, settings};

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
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(source) => return Err(self.io_error(source)),
        };
        // Read as an object first: serde would also fill the struct from an array.
        serde_json::from_slice::<Map<String, Value>>(&bytes)
            .and_then(|object| serde_json::from_value(Value::Object(object)))
            .map_err(|source| SettingsError::Parse {
                path: self.path.clone(),
                source,
            })
    }

    /// Replaces the file. One that cannot be loaded is left as it is and reported:
    /// replacing it would lose its content.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        self.load()?;
        json_file::replace(&self.path, settings).map_err(|source| self.io_error(source))
    }

    fn io_error(&self, source: io::Error) -> SettingsError {
        SettingsError::Io {
            path: self.path.clone(),
            source,
        }
    }
}
