//! The workspace file, its JSON shape and its name, and how the files of this module
//! are read and written.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use df_sql::Dialect;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::columns::TableColumns;
use super::{
    Caret, ExplorerLayout, ExportChoice, LocalHistory, OpenTab, QueryFile, QueryHistory, SavedDock,
    SavedLayout, SavedSplit, SavedTab, WorkspaceError,
};
use crate::json_file;

/// Everything saved for a project. Each save replaces one part and keeps the rest.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct WorkspaceFile {
    tabs: Vec<TabShape>,
    /// Absent while the tabs are in one pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) split: Option<SavedSplit>,
    /// Absent in files written before there was a history.
    #[serde(default)]
    pub(super) history: QueryHistory,
    /// Absent until the docks are first saved.
    #[serde(default)]
    pub(super) docks: Option<SavedLayout>,
    /// By console name. Absent in files written before there was a local history.
    #[serde(default)]
    pub(super) local_history: BTreeMap<String, LocalHistory>,
    /// The tables whose columns the user laid out. Absent in files written before
    /// that was kept.
    #[serde(default)]
    pub(super) columns: Vec<TableColumns>,
    /// By data source name. Absent in files written before schemas could be hidden.
    #[serde(default)]
    pub(super) hidden_schemas: BTreeMap<String, BTreeSet<String>>,
    /// Absent in files written before there were folders and bookmarks.
    #[serde(default)]
    pub(super) explorer: ExplorerLayout,
    /// Absent until something is exported.
    #[serde(default)]
    pub(super) export: Option<ExportChoice>,
    /// Absent until it is opened.
    #[serde(default)]
    pub(super) value_panel: Option<SavedDock>,
    /// The folders of the disk listed among the query files. Absent until one is attached.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) attached_folders: Vec<PathBuf>,
}

impl WorkspaceFile {
    pub(super) fn tabs(self) -> Vec<OpenTab> {
        self.tabs
            .into_iter()
            .map(|shape| OpenTab {
                tab: SavedTab {
                    data_source: shape.data_source,
                    text: shape.text,
                    caret: Caret {
                        line: shape.line,
                        column: shape.column,
                    },
                },
                title: shape.title,
                file: shape.file,
                dialect: shape.dialect.and_then(|name| Dialect::named(&name)),
            })
            .collect()
    }

    /// Replaces the tabs, and the split, which names them by their places.
    pub(super) fn set_tabs(&mut self, tabs: &[OpenTab], split: Option<SavedSplit>) {
        self.split = split;
        self.tabs = tabs
            .iter()
            .map(
                |OpenTab {
                     tab,
                     title,
                     file,
                     dialect,
                 }| TabShape {
                    data_source: tab.data_source.clone(),
                    text: tab.text.clone(),
                    line: tab.caret.line,
                    column: tab.caret.column,
                    title: title.clone(),
                    file: file.clone(),
                    dialect: dialect.map(|dialect| dialect.to_string()),
                },
            )
            .collect();
    }
}

#[derive(Serialize, Deserialize)]
struct TabShape {
    data_source: String,
    text: String,
    line: usize,
    column: usize,
    /// Absent unless one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// Absent in files written before there were query files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<QueryFile>,
    /// By name. Absent unless one was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dialect: Option<String>,
}

/// The folder that holds one file per project.
pub(super) fn projects(directory: &Path) -> PathBuf {
    directory.join("projects")
}

pub(super) fn path(directory: &Path, project: &str) -> PathBuf {
    projects(directory).join(format!("{}.json", json_file::escape(project)))
}

/// What the file holds; a file not there yet holds the default.
pub(super) fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, WorkspaceError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(source) => {
            return Err(WorkspaceError::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    serde_json::from_slice(&bytes).map_err(|source| WorkspaceError::Parse {
        path: path.to_owned(),
        source,
    })
}

pub(super) fn write(path: &Path, file: &impl Serialize) -> Result<(), WorkspaceError> {
    json_file::replace(path, file).map_err(|source| WorkspaceError::Io {
        path: path.to_owned(),
        source,
    })
}
