//! Named layouts of the docks, shared by every project: `layouts.json` in the
//! configuration folder, beside `projects/`.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{SavedLayout, WorkspaceError, file};

#[derive(Debug, thiserror::Error)]
pub enum LayoutError {
    #[error("a layout needs a name")]
    EmptyName,
    #[error("there is already a layout named `{0}`")]
    DuplicateName(String),
    #[error("there is no layout named `{0}`")]
    UnknownName(String),
    /// The layouts file cannot be read or written.
    #[error(transparent)]
    File(#[from] WorkspaceError),
}

/// A layout as a menu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedLayout {
    pub name: String,
    pub current: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct LayoutsFile {
    /// In the order they were first saved.
    layouts: Vec<Layout>,
    current: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Layout {
    name: String,
    docks: SavedLayout,
}

impl LayoutsFile {
    fn position(&self, name: &str) -> Result<usize, LayoutError> {
        self.layouts
            .iter()
            .position(|layout| layout.name == name)
            .ok_or_else(|| LayoutError::UnknownName(name.to_owned()))
    }

    fn check_free(&self, name: &str) -> Result<(), LayoutError> {
        if name.trim().is_empty() {
            Err(LayoutError::EmptyName)
        } else if self.position(name).is_ok() {
            Err(LayoutError::DuplicateName(name.to_owned()))
        } else {
            Ok(())
        }
    }

    fn is_current(&self, name: &str) -> bool {
        self.current.as_deref() == Some(name)
    }
}

/// The layouts under one configuration directory. A file that cannot be loaded is left
/// as it is and reported: replacing it would lose its content.
#[derive(Debug)]
pub struct LayoutStore {
    path: PathBuf,
}

impl LayoutStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            path: directory.into().join("layouts.json"),
        }
    }

    /// Adds a layout after the others and makes it current.
    pub fn save_new(&self, name: &str, docks: impl Into<SavedLayout>) -> Result<(), LayoutError> {
        self.update(|file| {
            file.check_free(name)?;
            file.layouts.push(Layout {
                name: name.to_owned(),
                docks: docks.into(),
            });
            file.current = Some(name.to_owned());
            Ok(())
        })
    }

    /// Replaces the docks of an existing layout. Which one is current does not change.
    pub fn save_changes(
        &self,
        name: &str,
        docks: impl Into<SavedLayout>,
    ) -> Result<(), LayoutError> {
        self.update(|file| {
            let position = file.position(name)?;
            file.layouts[position].docks = docks.into();
            Ok(())
        })
    }

    pub fn list(&self) -> Result<Vec<ListedLayout>, LayoutError> {
        let file = self.read()?;
        Ok(file
            .layouts
            .iter()
            .map(|layout| ListedLayout {
                name: layout.name.clone(),
                current: file.is_current(&layout.name),
            })
            .collect())
    }

    /// The docks of a layout, with sizes no dock could have brought into range.
    pub fn restore(&self, name: &str) -> Result<SavedLayout, LayoutError> {
        let file = self.read()?;
        let position = file.position(name)?;
        Ok(file.layouts[position].docks.within_limits())
    }

    /// Renames a layout, which keeps its place and stays current if it was.
    pub fn rename(&self, name: &str, new_name: &str) -> Result<(), LayoutError> {
        self.update(|file| {
            let position = file.position(name)?;
            if name == new_name {
                return Ok(());
            }
            file.check_free(new_name)?;
            if file.is_current(name) {
                file.current = Some(new_name.to_owned());
            }
            file.layouts[position].name = new_name.to_owned();
            Ok(())
        })
    }

    /// Removes a layout. If it was current, none is.
    pub fn delete(&self, name: &str) -> Result<(), LayoutError> {
        self.update(|file| {
            let position = file.position(name)?;
            if file.is_current(name) {
                file.current = None;
            }
            file.layouts.remove(position);
            Ok(())
        })
    }

    fn read(&self) -> Result<LayoutsFile, LayoutError> {
        Ok(file::read(&self.path)?)
    }

    /// Writes the file back only when `change` succeeds.
    fn update(
        &self,
        change: impl FnOnce(&mut LayoutsFile) -> Result<(), LayoutError>,
    ) -> Result<(), LayoutError> {
        let mut file = self.read()?;
        change(&mut file)?;
        Ok(file::write(&self.path, &file)?)
    }
}
