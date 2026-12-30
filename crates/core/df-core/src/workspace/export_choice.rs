//! How the user last exported rows, which the next export starts with.

use serde::{Deserialize, Serialize};

use super::{WorkspaceError, WorkspaceStore, file};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportChoice {
    /// The format's name, as the user chose it.
    pub format: String,
    /// What a delimited format was given; `None` for the others.
    pub fields: Option<FieldChoice>,
}

/// The options of a delimited format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChoice {
    pub header: bool,
    pub null_text: String,
}

impl WorkspaceStore {
    /// Replaces how the project's rows were last exported, with the same care as
    /// [`Self::save_tabs`].
    pub fn save_export(&self, project: &str, choice: &ExportChoice) -> Result<(), WorkspaceError> {
        self.update(project, |file| file.export = Some(choice.clone()))
    }

    /// How the project's rows were last exported; `None` until they are.
    pub fn load_export(&self, project: &str) -> Result<Option<ExportChoice>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        Ok(file.export)
    }
}
