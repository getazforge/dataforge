//! How the user arranged the explorer: the folders the data sources are in, and the
//! bookmarks.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{WorkspaceError, WorkspaceStore, file};
use crate::ObjectKind;

/// Between the folders of a path, as in `team/reports`.
pub const FOLDER_SEPARATOR: char = '/';

/// A folder is known by its path, and a data source by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplorerLayout {
    /// Every folder, with those that hold it.
    folders: BTreeSet<String>,
    /// The folder of each data source that is in one.
    placed: BTreeMap<String, String>,
    /// In the order they were made.
    bookmarks: Vec<Bookmark>,
}

/// A data source, or an object of it, that is kept at hand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub data_source: String,
    /// `None` for the data source itself.
    pub object: Option<BookmarkedObject>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkedObject {
    pub schema: String,
    pub kind: ObjectKind,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FolderError {
    #[error("a folder needs a name")]
    EmptyName,
    #[error("there is already a folder `{0}`")]
    Taken(String),
    #[error("`{0}` cannot be moved into itself")]
    IntoItself(String),
}

impl ExplorerLayout {
    /// The paths of the folders, each after the one that holds it.
    pub fn folders(&self) -> impl Iterator<Item = &str> {
        self.folders.iter().map(String::as_str)
    }

    pub fn folder_of(&self, data_source: &str) -> Option<&str> {
        self.placed.get(data_source).map(String::as_str)
    }

    /// Makes the folder and those that hold it, and answers with its path. One that is
    /// there already stays as it is.
    pub fn create_folder(&mut self, path: &str) -> Result<String, FolderError> {
        let path = clean(path)?;
        self.insert(&path);
        Ok(path)
    }

    /// Puts the data source in `folder`, which is made if it is not there, or at the top.
    pub fn place(&mut self, data_source: &str, folder: Option<&str>) -> Result<(), FolderError> {
        match folder {
            Some(folder) => {
                let folder = self.create_folder(folder)?;
                self.placed.insert(data_source.to_owned(), folder);
            }
            None => {
                self.placed.remove(data_source);
            }
        }
        Ok(())
    }

    /// Gives the folder another path, with everything it holds.
    pub fn rename_folder(&mut self, path: &str, to: &str) -> Result<(), FolderError> {
        let to = clean(to)?;
        if to == path {
            return Ok(());
        }
        if within(&to, path).is_some() {
            return Err(FolderError::IntoItself(path.to_owned()));
        }
        if self.folders.contains(&to) {
            return Err(FolderError::Taken(to));
        }
        self.relocate(path, Some(&to));
        Ok(())
    }

    /// Removes the folder. What it holds goes to the one it was in.
    pub fn delete_folder(&mut self, path: &str) {
        self.relocate(path, parent(path));
    }

    /// Follows the data sources that have another name now, given as `(from, to)`. All at
    /// once, as they may have taken each other's.
    pub fn rename_sources(&mut self, renamed: &[(String, String)]) {
        let name_now = |name: String| {
            let to = renamed.iter().find(|(from, _)| *from == name);
            to.map_or(name, |(_, to)| to.clone())
        };
        let placed = std::mem::take(&mut self.placed).into_iter();
        self.placed = placed
            .map(|(source, folder)| (name_now(source), folder))
            .collect();
        for bookmark in &mut self.bookmarks {
            bookmark.data_source = name_now(std::mem::take(&mut bookmark.data_source));
        }
    }

    /// Forgets a data source that is gone.
    pub fn remove_source(&mut self, data_source: &str) {
        self.placed.remove(data_source);
        self.bookmarks
            .retain(|bookmark| bookmark.data_source != data_source);
    }

    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    /// Makes the bookmark, or removes the one there is.
    pub fn toggle_bookmark(&mut self, bookmark: Bookmark) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|other| *other != bookmark);
        if self.bookmarks.len() == before {
            self.bookmarks.push(bookmark);
        }
    }

    fn insert(&mut self, path: &str) {
        let mut next = Some(path);
        while let Some(path) = next {
            self.folders.insert(path.to_owned());
            next = parent(path);
        }
    }

    /// Moves what is in the folder `from` to `to`, or to the top.
    fn relocate(&mut self, from: &str, to: Option<&str>) {
        let moved = |path: &str| match (within(path, from)?, to) {
            ("", to) => Some(to.map(str::to_owned)),
            (rest, None) => Some(Some(rest.to_owned())),
            (rest, Some(to)) => Some(Some(format!("{to}{FOLDER_SEPARATOR}{rest}"))),
        };
        for path in std::mem::take(&mut self.folders) {
            match moved(&path) {
                Some(Some(path)) => self.insert(&path),
                Some(None) => {}
                None => {
                    self.folders.insert(path);
                }
            }
        }
        for (source, folder) in std::mem::take(&mut self.placed) {
            let folder = moved(&folder).unwrap_or(Some(folder));
            if let Some(folder) = folder {
                self.placed.insert(source, folder);
            }
        }
    }
}

/// The folder that holds `path`; `None` at the top.
pub fn parent(path: &str) -> Option<&str> {
    path.rsplit_once(FOLDER_SEPARATOR).map(|(parent, _)| parent)
}

/// What is left of `path` inside `folder`: nothing for the folder itself.
fn within<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder)?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix(FOLDER_SEPARATOR)
}

fn clean(path: &str) -> Result<String, FolderError> {
    let names = path.split(FOLDER_SEPARATOR).map(str::trim);
    let names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
    if names.is_empty() {
        return Err(FolderError::EmptyName);
    }
    Ok(names.join("/"))
}

impl WorkspaceStore {
    /// Replaces how the project's explorer is arranged, with the same care as
    /// [`Self::save_tabs`].
    pub fn save_explorer_layout(
        &self,
        project: &str,
        layout: &ExplorerLayout,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.explorer = layout.clone())
    }

    /// How the project's explorer is arranged; nothing is until the user does.
    pub fn load_explorer_layout(&self, project: &str) -> Result<ExplorerLayout, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.explorer)
    }
}
