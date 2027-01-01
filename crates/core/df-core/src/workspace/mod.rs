//! What the app had open and what it ran, kept per project so that it survives a
//! restart: one JSON file per project under `projects/` in the configuration folder, and
//! beside them one for the named layouts and one for the windows, which all projects share.
//! It is plain data, so loading it opens no session.

mod attached_folders;
mod columns;
mod explorer_layout;
mod export_choice;
mod file;
mod history;
mod layouts;
mod local_history;
mod query_files;
mod recent;
#[cfg(test)]
mod tests;
mod windows;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use df_sql::Dialect;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use columns::{ColumnLayout, LaidColumn, SavedColumn, TableKey};
pub use explorer_layout::{
    Bookmark, BookmarkedObject, ExplorerLayout, FOLDER_SEPARATOR, FolderError,
    parent as parent_folder,
};
pub use export_choice::{ExportChoice, FieldChoice};
pub use history::{HistoryEntry, HistoryOutcome, QueryHistory};
pub use layouts::{LayoutError, LayoutStore, ListedLayout};
pub use local_history::{DiffLine, LocalHistory, REVISIONS_PER_CONSOLE, Revision};
pub use query_files::{
    DiskFolder, QueryFile, QueryFileError, QueryFileStore, QueryFolder, checked_name, read_folder,
};
pub use recent::{AfterClose, RecentProject, after_close};
pub use windows::WindowPlace;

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

/// A query tab with the query file it edits, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTab {
    pub tab: SavedTab,
    /// The name the tab was given; `None` for one named after its number or its file.
    pub title: Option<String>,
    pub file: Option<QueryFile>,
    /// The one chosen for a tab whose data source is not there to say it.
    pub dialect: Option<Dialect>,
}

impl From<SavedTab> for OpenTab {
    fn from(tab: SavedTab) -> Self {
        Self {
            tab,
            title: None,
            file: None,
            dialect: None,
        }
    }
}

/// How the open tabs are divided between two panes. A tab that both show is in both lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSplit {
    /// The second pane is under the first, and not at its right.
    pub down: bool,
    /// The places in the list of tabs of those each pane has, in the pane's order.
    pub panes: [Vec<usize>; 2],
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

/// The docks every layout has, as they were left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedDocks {
    pub left: SavedDock,
    pub bottom: SavedDock,
}

/// All the docks around the editor area, as they were left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub left: SavedDock,
    pub bottom: SavedDock,
    /// Absent in layouts saved before there was a dock on the right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<SavedDock>,
}

impl From<SavedDocks> for SavedLayout {
    fn from(SavedDocks { left, bottom }: SavedDocks) -> Self {
        Self {
            left,
            bottom,
            right: None,
        }
    }
}

impl SavedLayout {
    /// The docks with sizes no dock could have brought into range.
    fn within_limits(self) -> Self {
        Self {
            left: self.left.within_limits(),
            bottom: self.bottom.within_limits(),
            right: self.right.map(SavedDock::within_limits),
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

    /// Replaces the project's open tabs, given in their order, in one pane. A file that cannot be
    /// loaded is left as it is and reported: replacing it would lose its content.
    pub fn save_tabs(&self, project: &str, tabs: &[OpenTab]) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.set_tabs(tabs, None))
    }

    /// [`Self::save_tabs`] for tabs that edit no query file.
    pub fn save(&self, project: &str, tabs: &[SavedTab]) -> Result<(), WorkspaceError> {
        let tabs: Vec<_> = tabs.iter().cloned().map(OpenTab::from).collect();
        self.save_tabs(project, &tabs)
    }

    /// Whether the project has a saved workspace, which may hold no tabs.
    pub fn is_saved(&self, project: &str) -> bool {
        file::path(&self.directory, project).exists()
    }

    /// The project's tabs in their order. A project never saved has none.
    pub fn load_tabs(&self, project: &str) -> Result<Vec<OpenTab>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.tabs())
    }

    /// How those tabs are divided between two panes; `None` when they are in one.
    pub fn load_split(&self, project: &str) -> Result<Option<SavedSplit>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.split)
    }

    /// [`Self::load_tabs`] without the query files they edit.
    pub fn load(&self, project: &str) -> Result<Vec<SavedTab>, WorkspaceError> {
        let tabs = self.load_tabs(project)?;
        Ok(tabs.into_iter().map(|open| open.tab).collect())
    }

    /// Replaces how the project's docks were left, with the same care as [`Self::save_tabs`].
    pub fn save_docks(
        &self,
        project: &str,
        docks: impl Into<SavedLayout>,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.docks = Some(docks.into()))
    }

    /// How the project's docks were left, with sizes no dock could have brought into
    /// range. `None` when they were never saved.
    pub fn load_docks(&self, project: &str) -> Result<Option<SavedLayout>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.docks.map(SavedLayout::within_limits))
    }

    /// Replaces how the panel beside the project's grids that shows a value was left, with
    /// the same care as [`Self::save_tabs`].
    pub fn save_value_panel(&self, project: &str, panel: SavedDock) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.value_panel = Some(panel))
    }

    /// How that panel was left; `None` until it is opened.
    pub fn load_value_panel(&self, project: &str) -> Result<Option<SavedDock>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.value_panel.map(SavedDock::within_limits))
    }

    /// Replaces the project's query history, with the same care as
    /// [`Self::save_tabs`].
    pub fn save_history(
        &self,
        project: &str,
        history: &QueryHistory,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.history = history.clone())
    }

    /// Replaces the open tabs and their split, the docks when there are any, and the
    /// history when it is given, in one write and with the same care as [`Self::save_tabs`].
    pub fn save_open(
        &self,
        project: &str,
        tabs: &[OpenTab],
        split: Option<SavedSplit>,
        docks: Option<SavedLayout>,
        history: Option<&QueryHistory>,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| {
            file.set_tabs(tabs, split);
            if docks.is_some() {
                file.docks = docks;
            }
            if let Some(history) = history {
                file.history = history.clone();
            }
        })
    }

    /// The project's query history. A project never saved has an empty one.
    pub fn load_history(&self, project: &str) -> Result<QueryHistory, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.history)
    }

    /// Replaces the revisions of the project's console `console`, with the same care as
    /// [`Self::save_tabs`].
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

    /// Replaces the schemas the explorer leaves out of the tree of `data_source`, with
    /// the same care as [`Self::save`]. The hidden ones are kept, and not the shown, so
    /// that a schema created later shows up.
    pub fn save_hidden_schemas(
        &self,
        project: &str,
        data_source: &str,
        hidden: &BTreeSet<String>,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| {
            file.hidden_schemas
                .insert(data_source.to_owned(), hidden.clone());
        })
    }

    /// The schemas hidden in the tree of `data_source`; none until one is.
    pub fn load_hidden_schemas(
        &self,
        project: &str,
        data_source: &str,
    ) -> Result<BTreeSet<String>, WorkspaceError> {
        let mut file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.hidden_schemas.remove(data_source).unwrap_or_default())
    }

    fn update(
        &self,
        project: &str,
        change: impl FnOnce(&mut file::WorkspaceFile),
    ) -> Result<(), WorkspaceError> {
        update(&file::path(&self.directory, project), change)
    }
}

/// Changes what the file holds; one not there yet holds the default.
fn update<T: DeserializeOwned + Default + Serialize>(
    path: &Path,
    change: impl FnOnce(&mut T),
) -> Result<(), WorkspaceError> {
    // Each part of the file may be saved from its own thread, and a save writes back
    // the parts it read.
    static UPDATES: Mutex<()> = Mutex::new(());
    let _alone = UPDATES.lock().unwrap_or_else(PoisonError::into_inner);

    let mut file = file::read(path)?;
    change(&mut file);
    file::write(path, &file)
}
