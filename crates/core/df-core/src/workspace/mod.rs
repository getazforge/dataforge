//! What the app had open and what it ran, kept per project so that it survives a
//! restart: one JSON file per project under `projects/` in the configuration folder, and one
//! beside them for the named layouts all projects share. It is plain data, so loading it
//! opens no session.

mod columns;
mod file;
mod history;
mod layouts;
mod local_history;
mod recent;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use columns::{ColumnLayout, LaidColumn, SavedColumn, TableKey};
pub use history::{HistoryEntry, HistoryOutcome, QueryHistory};
pub use layouts::{LayoutError, LayoutStore, ListedLayout};
pub use local_history::{DiffLine, LocalHistory, REVISIONS_PER_CONSOLE, Revision};
pub use recent::{AfterClose, RecentProject, after_close};

/// Where the caret of a tab is, both counted from 1; the column counts characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub line: usize,
    pub column: usize,
}

/// An open query tab as it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTab {
    /// The name of the connection the tab is bound to.
    pub data_source: String,
    pub text: String,
    pub caret: Caret,
}

/// The range a loaded dock size is brought into: under the first a dock cannot be
/// used, and the second is past any screen.
const DOCK_SIZES: (f32, f32) = (100., 4000.);

/// How a dock was left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDock {
    /// Its width or height, in logical pixels, along the axis it resizes on.
    pub size: f32,
    pub open: bool,
}

impl SavedDock {
    fn within_limits(self) -> Self {
        let (min, max) = DOCK_SIZES;
        Self {
            size: self.size.clamp(min, max),
            ..self
        }
    }
}

/// The docks around the editor area, as they were left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDocks {
    pub left: SavedDock,
    pub bottom: SavedDock,
}

impl SavedDocks {
    /// The docks with sizes no dock could have brought into range.
    fn within_limits(self) -> Self {
        Self {
            left: self.left.within_limits(),
            bottom: self.bottom.within_limits(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is not valid: {source}", path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
}

/// The workspaces under one configuration directory.
#[derive(Debug)]
pub struct WorkspaceStore {
    directory: PathBuf,
}

impl WorkspaceStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    /// Replaces the project's open tabs, given in their order. A file that cannot be
    /// loaded is left as it is and reported: replacing it would lose its content.
    pub fn save(&self, project: &str, tabs: &[SavedTab]) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.set_tabs(tabs))
    }

    /// Whether the project has a saved workspace, which may hold no tabs.
    pub fn is_saved(&self, project: &str) -> bool {
        file::path(&self.directory, project).exists()
    }

    /// The project's tabs in their order. A project never saved has none.
    pub fn load(&self, project: &str) -> Result<Vec<SavedTab>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.tabs())
    }

    /// Replaces how the project's docks were left, with the same care as [`Self::save`].
    pub fn save_docks(&self, project: &str, docks: SavedDocks) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.docks = Some(docks))
    }

    /// How the project's docks were left, with sizes no dock could have brought into
    /// range. `None` when they were never saved.
    pub fn load_docks(&self, project: &str) -> Result<Option<SavedDocks>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.docks.map(SavedDocks::within_limits))
    }

    /// Replaces the project's query history, with the same care as [`Self::save`].
    pub fn save_history(
        &self,
        project: &str,
        history: &QueryHistory,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.history = history.clone())
    }

    /// The project's query history. A project never saved has an empty one.
    pub fn load_history(&self, project: &str) -> Result<QueryHistory, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.history)
    }

    /// Replaces the revisions of the project's console `console`, with the same care as
    /// [`Self::save`].
    pub fn save_local_history(
        &self,
        project: &str,
        console: &str,
        history: &LocalHistory,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| {
            file.local_history
                .insert(console.to_owned(), history.clone());
        })
    }

    /// The revisions of the project's console `console`. A console never saved has none.
    pub fn load_local_history(
        &self,
        project: &str,
        console: &str,
    ) -> Result<LocalHistory, WorkspaceError> {
        let mut file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.local_history.remove(console).unwrap_or_default())
    }

    fn update(
        &self,
        project: &str,
        change: impl FnOnce(&mut file::WorkspaceFile),
    ) -> Result<(), WorkspaceError> {
        let path = file::path(&self.directory, project);
        let mut file = file::read(&path)?;
        change(&mut file);
        file::write(&path, &file)
    }
}
