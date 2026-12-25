//! What the app had open and what it ran, kept per project so that it survives a
//! restart: one JSON file per project under `projects/` in the configuration folder. It is plain data, so
//! loading it opens no session.

mod file;
mod history;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub use history::{HistoryEntry, HistoryOutcome, QueryHistory};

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

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is not a valid workspace: {source}", path.display())]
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
        Ok(file::read(&file::path(&self.directory, project))?.tabs())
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
        Ok(file::read(&file::path(&self.directory, project))?.history)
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
