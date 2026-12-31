//! The dialects chosen for query files, in one JSON file beside their folders: the files
//! themselves hold nothing but their text.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use df_sql::Dialect;

use super::{QueryFile, QueryFileError, QueryFileStore, Result};
use crate::json_file;

/// Not listed among the query files, for it lacks their ending.
const NAME: &str = "dialects.json";

/// The names of the dialects, by [`key`].
type Dialects = BTreeMap<String, String>;

impl QueryFileStore {
    /// The dialect last chosen for the file. A choice that cannot be read is none.
    pub fn dialect(&self, file: &QueryFile) -> Option<Dialect> {
        Dialect::named(self.dialects().get(&key(file))?)
    }

    pub fn set_dialect(&self, file: &QueryFile, dialect: Dialect) -> Result<()> {
        let mut dialects = self.dialects();
        dialects.insert(key(file), dialect.to_string());
        self.write_dialects(&dialects)
    }

    /// Gives the dialect of a file that is gone to the one it became, if any, in place
    /// of what an earlier file of that name left.
    pub(super) fn move_dialect(&self, from: &QueryFile, to: Option<&QueryFile>) {
        let before = self.dialects();
        let mut dialects = before.clone();
        let moved = dialects.remove(&key(from));
        if let Some(to) = to {
            dialects.remove(&key(to));
            dialects.extend(moved.map(|dialect| (key(to), dialect)));
        }
        if dialects != before {
            // The file itself has changed by now: failing here would deny that.
            let _ = self.write_dialects(&dialects);
        }
    }

    fn dialects(&self) -> Dialects {
        let bytes = self.dialects_path().ok().and_then(|at| fs::read(at).ok());
        bytes
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn write_dialects(&self, dialects: &Dialects) -> Result<()> {
        let path = self.dialects_path()?;
        json_file::replace(&path, dialects).map_err(|source| QueryFileError::Io { path, source })
    }

    fn dialects_path(&self) -> Result<PathBuf> {
        self.path(&QueryFile {
            folder: String::new(),
            name: NAME.to_owned(),
            directory: None,
        })
    }
}

/// The file's path under the project's folder, where neither part holds a `/`, or on disk
/// for one of an attached folder.
fn key(file: &QueryFile) -> String {
    match &file.directory {
        Some(directory) => format!("{}/{}", directory.display(), file.name),
        None => format!("{}/{}", file.folder, file.name),
    }
}
