//! Query files: ordinary `.sql` files under `queries/<project>/<data source>/` in the
//! configuration folder, which the user may also change with other programs. Symbolic
//! links in there are not followed, so nothing outside the folder is read or written.
//! A file of a folder the user attached is one too, and stays where it is.

mod dialects;
mod disk;
#[cfg(test)]
mod tests;

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::json_file;
pub use disk::{DiskFolder, read_folder};

const ENDING: &str = ".sql";

/// Which file it is; it may be gone by now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryFile {
    /// The folder as it is named on disk, empty for a file beside the folders.
    folder: String,
    name: String,
    /// Where on disk it is, for a file that is not one of the project's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directory: Option<PathBuf>,
}

impl QueryFile {
    /// The folder on disk it is in, for a file that is not one of the project's own.
    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    /// Its name with the ending.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The name on disk of the folder it is in, which tells apart two that show the same
    /// data source; empty for a file beside the folders.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The data source whose folder it is in; empty for a file beside the folders and for
    /// one of an attached folder. A folder made by hand goes by its own name.
    pub fn data_source(&self) -> String {
        json_file::unescape(&self.folder).unwrap_or_else(|| self.folder.clone())
    }
}

/// The query files of a data source, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryFolder {
    pub data_source: String,
    pub files: Vec<QueryFile>,
}

#[derive(Debug, thiserror::Error)]
pub enum QueryFileError {
    #[error("a name is needed")]
    EmptyName,
    #[error("`{0}` cannot be a name")]
    InvalidName(String),
    #[error("`{0}` already exists")]
    NameTaken(String),
    /// The file is not as it was last read or written, or is gone.
    #[error("`{0}` changed on disk")]
    Changed(String),
    #[error("{} is a link", .0.display())]
    Link(PathBuf),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

impl QueryFileError {
    /// Whether the file is not there.
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }
}

type Result<T> = std::result::Result<T, QueryFileError>;

/// The query files of one project.
#[derive(Clone, Debug)]
pub struct QueryFileStore {
    directory: PathBuf,
}

impl QueryFileStore {
    pub fn new(config_dir: &Path, project: &str) -> Self {
        Self {
            directory: config_dir.join("queries").join(json_file::escape(project)),
        }
    }

    /// The files by data source; one without files is left out.
    pub fn list(&self) -> Result<Vec<QueryFolder>> {
        let mut folders = Vec::new();
        for (name, kind) in entries(&self.directory)? {
            if kind.is_dir() {
                folders.push(name);
            }
        }
        // The files beside the folders.
        folders.push(String::new());
        let mut listed = Vec::new();
        for folder in folders {
            let mut files: Vec<_> = entries(&self.directory.join(&folder))?
                .into_iter()
                .filter(|(name, kind)| kind.is_file() && has_ending(name))
                .map(|(name, _)| QueryFile {
                    folder: folder.clone(),
                    name,
                    directory: None,
                })
                .collect();
            files.sort_by_cached_key(|file| (file.name.to_lowercase(), file.name.clone()));
            if let Some(first) = files.first() {
                listed.push(QueryFolder {
                    data_source: first.data_source(),
                    files,
                });
            }
        }
        listed.sort_by_cached_key(|folder| folder.data_source.to_lowercase());
        Ok(listed)
    }

    /// Creates an empty file under the first free name: `query_1.sql`, `query_2.sql`, …
    pub fn create(&self, data_source: &str) -> Result<QueryFile> {
        let folder = json_file::escape(data_source);
        let mut number = 1;
        loop {
            let file = QueryFile {
                folder: folder.clone(),
                name: format!("query_{number}{ENDING}"),
                directory: None,
            };
            let path = self.path(&file)?;
            let created = path
                .parent()
                .map_or(Ok(()), forge_files::create_dir)
                .and_then(|()| forge_files::create_file(&path));
            match created {
                Ok(_) => {
                    // Another program may have deleted a file of this name.
                    self.move_dialect(&file, None);
                    return Ok(file);
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(source) => return Err(QueryFileError::Io { path, source }),
            }
        }
    }

    pub fn read(&self, file: &QueryFile) -> Result<String> {
        let path = self.path(file)?;
        fs::read_to_string(&path).map_err(|source| QueryFileError::Io { path, source })
    }

    /// Writes `text` over what was last read from the file or written to it, `known`.
    /// A file that holds something else by now, or is gone, is left as it is.
    pub fn save(&self, file: &QueryFile, known: &str, text: &str) -> Result<()> {
        match self.read(file) {
            Ok(held) if held == text => Ok(()),
            Ok(held) if held == known => self.overwrite(file, text),
            Ok(_) => Err(QueryFileError::Changed(file.name.clone())),
            Err(err) if err.is_missing() => Err(QueryFileError::Changed(file.name.clone())),
            Err(err) => Err(err),
        }
    }

    /// Writes `text` whatever the file holds, or makes the file when it is gone.
    pub fn overwrite(&self, file: &QueryFile, text: &str) -> Result<()> {
        let path = self.path(file)?;
        // What the user keeps elsewhere stays readable and runnable by whoever could.
        let permissions = file
            .directory
            .as_ref()
            .and_then(|_| fs::metadata(&path).ok())
            .map(|found| found.permissions());
        json_file::replace_with(&path, |out| {
            if let Some(permissions) = permissions {
                out.set_permissions(permissions)?;
            }
            out.write_all(text.as_bytes())
        })
        .map_err(|source| QueryFileError::Io { path, source })
    }

    /// Renames the file inside its folder. `name` gets the ending when it lacks it.
    pub fn rename(&self, file: &QueryFile, name: &str) -> Result<QueryFile> {
        let mut name = name.trim().to_owned();
        if !has_ending(&name) {
            name.push_str(ENDING);
        }
        if name.len() == ENDING.len() {
            return Err(QueryFileError::EmptyName);
        }
        let renamed = QueryFile {
            name,
            ..file.clone()
        };
        if renamed == *file {
            return Ok(renamed);
        }
        let (from, to) = (self.path(file)?, self.path(&renamed)?);
        // Renaming would replace what is there without a word.
        if fs::symlink_metadata(&to).is_ok() {
            return Err(QueryFileError::NameTaken(renamed.name));
        }
        fs::rename(&from, &to).map_err(|source| QueryFileError::Io { path: from, source })?;
        self.move_dialect(file, Some(&renamed));
        Ok(renamed)
    }

    /// Deletes the file; one that is gone already stays gone.
    pub fn delete(&self, file: &QueryFile) -> Result<()> {
        let path = self.path(file)?;
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(QueryFileError::Io { path, source })
            }
            _ => {
                self.move_dialect(file, None);
                Ok(())
            }
        }
    }

    /// Where the file is on disk.
    pub fn path(&self, file: &QueryFile) -> Result<PathBuf> {
        let folder = match (&file.directory, file.folder.as_str()) {
            (Some(directory), _) => directory.clone(),
            (None, "") => self.directory.clone(),
            (None, folder) => self.directory.join(plain(folder)?),
        };
        let path = folder.join(plain(&file.name)?);
        for path in [&folder, &path] {
            if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
                return Err(QueryFileError::Link(path.clone()));
            }
        }
        Ok(path)
    }
}

/// `name` as typed for a console without a file, which takes what a file of that name could.
pub fn checked_name(name: &str) -> Result<&str> {
    match name.trim() {
        "" => Err(QueryFileError::EmptyName),
        name => plain(name),
    }
}

/// `name`, if joining it to a folder names something directly inside.
fn plain(name: &str) -> Result<&str> {
    let mut components = Path::new(name).components();
    let single = matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    );
    if single && !name.contains(['/', '\\', '\0']) {
        Ok(name)
    } else {
        Err(QueryFileError::InvalidName(name.to_owned()))
    }
}

fn has_ending(name: &str) -> bool {
    name.len()
        .checked_sub(ENDING.len())
        .and_then(|start| name.get(start..))
        .is_some_and(|ending| ending.eq_ignore_ascii_case(ENDING))
}

/// What is directly in the directory, which may not be there yet. A name that is not
/// Unicode is left out; the kind of a link is a link.
fn entries(directory: &Path) -> Result<Vec<(String, fs::FileType)>> {
    let failed = |source| QueryFileError::Io {
        path: directory.to_owned(),
        source,
    };
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(failed(err)),
    };
    let mut listed = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        if let Ok(name) = entry.file_name().into_string() {
            listed.push((name, entry.file_type().map_err(failed)?));
        }
    }
    Ok(listed)
}
