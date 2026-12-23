//! The workspace file: its JSON shape and its name.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Caret, SavedTab, WorkspaceError};
use crate::json_file;

#[derive(Serialize, Deserialize)]
struct WorkspaceFile {
    tabs: Vec<TabShape>,
}

#[derive(Serialize, Deserialize)]
struct TabShape {
    data_source: String,
    text: String,
    line: usize,
    column: usize,
}

pub(super) fn path(directory: &Path, project: &str) -> PathBuf {
    directory
        .join("projects")
        .join(format!("{}.json", json_file::escape(project)))
}

pub(super) fn read(path: &Path) -> Result<Vec<SavedTab>, WorkspaceError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(WorkspaceError::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let file: WorkspaceFile =
        serde_json::from_slice(&bytes).map_err(|source| WorkspaceError::Parse {
            path: path.to_owned(),
            source,
        })?;
    Ok(file
        .tabs
        .into_iter()
        .map(|tab| SavedTab {
            data_source: tab.data_source,
            text: tab.text,
            caret: Caret {
                line: tab.line,
                column: tab.column,
            },
        })
        .collect())
}

pub(super) fn write(path: &Path, tabs: &[SavedTab]) -> Result<(), WorkspaceError> {
    let file = WorkspaceFile {
        tabs: tabs
            .iter()
            .map(|tab| TabShape {
                data_source: tab.data_source.clone(),
                text: tab.text.clone(),
                line: tab.caret.line,
                column: tab.caret.column,
            })
            .collect(),
    };
    json_file::replace(path, &file).map_err(|source| WorkspaceError::Io {
        path: path.to_owned(),
        source,
    })
}
