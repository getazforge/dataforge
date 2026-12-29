//! A data source built from SQL files. The files are read into the catalog model the
//! drivers fill from a server, so the explorer and compare use them alike. Nothing is
//! connected to.

mod read;
mod session;
#[cfg(test)]
mod tests;
mod types;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use df_driver_api::{ForeignKey, KeyInfo, SequenceDefinition, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::compare::NotCompared;

pub(crate) use session::DdlSession;

/// The schema of a name written without one, when nothing says otherwise.
pub const DEFAULT_SCHEMA: &str = "public";

/// What a DDL data source is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DdlSource {
    /// Read in this order.
    pub files: Vec<PathBuf>,
    /// The data sources it is applied to.
    #[serde(default)]
    pub mappings: Vec<DdlMapping>,
}

/// A schema of a live data source that the files describe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DdlMapping {
    pub data_source: String,
    pub schema: String,
}

impl DdlSource {
    /// Follows a data source that was renamed to `new_name`, or with `None` removed, so
    /// that no mapping points at a missing one. Says whether a mapping changed.
    pub(crate) fn retarget(&mut self, name: &str, new_name: Option<&str>) -> bool {
        if !self.mappings.iter().any(|m| m.data_source == name) {
            return false;
        }
        match new_name {
            Some(new_name) => {
                for mapping in &mut self.mappings {
                    if mapping.data_source == name {
                        new_name.clone_into(&mut mapping.data_source);
                    }
                }
            }
            None => self.mappings.retain(|m| m.data_source != name),
        }
        true
    }

    /// Reads the files; an unqualified name is one of `default_schema`.
    pub fn load(&self, default_schema: &str) -> Result<DdlCatalog, CoreError> {
        let scripts = self
            .files
            .iter()
            .map(|path| read_file(path))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(DdlCatalog::read(&scripts, default_schema))
    }
}

fn read_file(path: &Path) -> Result<String, CoreError> {
    std::fs::read_to_string(path).map_err(|source| CoreError::DdlFile {
        path: path.to_owned(),
        source,
    })
}

/// What the files define.
#[derive(Debug, Default)]
pub struct DdlCatalog {
    pub schemas: BTreeMap<String, DdlSchema>,
    /// Statements that define something the catalog does not hold.
    pub not_loaded: Vec<NotCompared>,
}

#[derive(Debug, Default)]
pub struct DdlSchema {
    pub tables: BTreeMap<String, DdlTable>,
    /// With those that serial columns make.
    pub sequences: BTreeMap<String, SequenceDefinition>,
}

#[derive(Debug, Default)]
pub struct DdlTable {
    pub definition: TableDefinition,
    pub keys: Vec<KeyInfo>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Why `definition` may miss a part of the table.
    pub incomplete: Option<String>,
}
