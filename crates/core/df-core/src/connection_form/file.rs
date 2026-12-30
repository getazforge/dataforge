//! The data source a database file proposes. The engine is told by the file's content,
//! never by its name.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use df_driver_api::{Engine, SslMode};

use super::draft::free_name;
use super::{ConnectionFields, DataSourceDraft};

/// The first bytes of every SQLite 3 database.
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// Why a file could not be looked at, or could not be used.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("cannot read `{}`: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    /// A connection configuration holds its path as text.
    #[error("the path `{}` is not valid UTF-8", .0.display())]
    NotUtf8(PathBuf),
}

/// The data source to propose for the file at `path`, under a name none of
/// `names_in_use` has. `None` when the file is not a SQLite database.
pub fn draft_from_file(
    path: &Path,
    names_in_use: &[&str],
) -> Result<Option<DataSourceDraft>, FileError> {
    let header = read_header(path).map_err(|source| FileError::Read {
        path: path.to_owned(),
        source,
    })?;
    if header != SQLITE_HEADER {
        return Ok(None);
    }
    let text = path
        .to_str()
        .ok_or_else(|| FileError::NotUtf8(path.to_owned()))?;
    let stem = path.file_stem().unwrap_or(path.as_os_str());
    Ok(Some(DataSourceDraft {
        name: free_name(stem.to_string_lossy().into_owned(), names_in_use),
        fields: ConnectionFields {
            engine: Engine::Sqlite,
            host: String::new(),
            port: 0,
            database: String::new(),
            user: None,
            path: text.to_owned(),
        },
        read_only: false,
        ssl_mode: SslMode::default(),
        ssh: None,
        properties: Vec::new(),
    }))
}

/// As much of the header as the file has.
fn read_header(path: &Path) -> io::Result<Vec<u8>> {
    let mut header = Vec::new();
    File::open(path)?
        .take(SQLITE_HEADER.len() as u64)
        .read_to_end(&mut header)?;
    Ok(header)
}

#[cfg(test)]
mod tests;
