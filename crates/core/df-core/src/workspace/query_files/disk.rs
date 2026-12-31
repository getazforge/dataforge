//! A folder of the disk as the files list it, one level at a time.

use std::path::{Path, PathBuf};

use super::{QueryFile, Result, entries, has_ending};

/// What is directly in a folder, each by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskFolder {
    pub folders: Vec<PathBuf>,
    /// The `.sql` files.
    pub files: Vec<QueryFile>,
}

/// Reads the folder, which has to be there. Hidden entries, such as `.git`, and links are
/// left out.
pub fn read_folder(directory: &Path) -> Result<DiskFolder> {
    // `entries` answers nothing for a folder that is gone.
    std::fs::metadata(directory).map_err(|source| super::QueryFileError::Io {
        path: directory.to_owned(),
        source,
    })?;
    let mut entries = entries(directory)?;
    entries.retain(|(name, _)| !name.starts_with('.'));
    entries.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
    let mut found = DiskFolder::default();
    for (name, kind) in entries {
        if kind.is_dir() {
            found.folders.push(directory.join(name));
        } else if kind.is_file() && has_ending(&name) {
            found.files.push(QueryFile {
                folder: String::new(),
                name,
                directory: Some(directory.to_owned()),
            });
        }
    }
    Ok(found)
}
