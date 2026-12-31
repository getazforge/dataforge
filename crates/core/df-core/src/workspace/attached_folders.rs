//! The folders of the disk a project lists among its query files. Only their paths are
//! kept: attaching and detaching change nothing in them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{WorkspaceError, WorkspaceStore, file};

impl WorkspaceStore {
    /// The project's attached folders, in the order they were attached.
    pub fn load_attached_folders(&self, project: &str) -> Result<Vec<PathBuf>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.attached_folders)
    }

    /// Adds the folder under its real path, which is returned; one already attached stays
    /// where it is.
    pub fn attach_folder(&self, project: &str, folder: &Path) -> Result<PathBuf, WorkspaceError> {
        let failed = |source| WorkspaceError::Io {
            path: folder.to_owned(),
            source,
        };
        let real = fs::canonicalize(folder).map_err(failed)?;
        if !fs::metadata(&real).map_err(failed)?.is_dir() {
            return Err(failed(io::ErrorKind::NotADirectory.into()));
        }
        // The workspace file holds text.
        if real.to_str().is_none() {
            let why = "the path is not valid Unicode";
            return Err(failed(io::Error::new(io::ErrorKind::InvalidData, why)));
        }
        self.update(project, |file| {
            if !file.attached_folders.contains(&real) {
                file.attached_folders.push(real.clone());
            }
        })?;
        Ok(real)
    }

    pub fn detach_folder(&self, project: &str, folder: &Path) -> Result<(), WorkspaceError> {
        self.update(project, |file| {
            file.attached_folders.retain(|attached| attached != folder);
        })
    }
}
