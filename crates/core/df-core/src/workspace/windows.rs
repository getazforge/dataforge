//! Where the windows beside the main one were left: `windows.json` in the configuration
//! folder, beside `projects/`, as every project opens the same ones.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{WorkspaceError, WorkspaceStore, file};

/// The place and size of a window, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

type Places = BTreeMap<String, WindowPlace>;

impl WorkspaceStore {
    fn windows(&self) -> PathBuf {
        self.directory.join("windows.json")
    }

    /// Replaces where the window called `name` was left, with the same care as
    /// [`Self::save_tabs`].
    pub fn save_window(&self, name: &str, place: WindowPlace) -> Result<(), WorkspaceError> {
        super::update(&self.windows(), |places: &mut Places| {
            places.insert(name.to_owned(), place);
        })
    }

    /// Where the window called `name` was left; `None` when it never was.
    pub fn load_window(&self, name: &str) -> Result<Option<WindowPlace>, WorkspaceError> {
        let places: Places = file::read(&self.windows())?;
        Ok(places.get(name).copied())
    }
}
