//! Which projects exist, read from the files the store writes, and what follows closing
//! one.

use std::fs;
use std::io;
use std::time::SystemTime;

use super::{WorkspaceError, WorkspaceStore, file};
use crate::json_file;

/// A saved project as a list of recent ones shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProject {
    pub name: String,
    pub saved_at: SystemTime,
}

/// What the application shows once a project is closed. It never exits on its own, nor
/// asks to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterClose {
    /// The windows of the other open projects stay.
    OtherProjects,
    /// It was the last one: the start window, listing these.
    StartWindow { recent: Vec<RecentProject> },
}

/// What follows closing one of `open_projects` projects, the closed one included.
pub fn after_close(open_projects: usize, recent: Vec<RecentProject>) -> AfterClose {
    if open_projects > 1 {
        AfterClose::OtherProjects
    } else {
        AfterClose::StartWindow { recent }
    }
}

impl WorkspaceStore {
    /// The saved projects, the last saved first. No file is opened, so a damaged or
    /// unreadable one is listed too.
    pub fn recent_projects(&self) -> Result<Vec<RecentProject>, WorkspaceError> {
        let folder = file::projects(&self.directory);
        let failed = |source| WorkspaceError::Io {
            path: folder.clone(),
            source,
        };
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(failed(err)),
        };
        let mut recent = Vec::new();
        for entry in entries {
            let entry = entry.map_err(failed)?;
            let Some(name) = entry.file_name().to_str().and_then(project_name) else {
                continue;
            };
            let saved_at = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map_err(failed)?;
            recent.push(RecentProject { name, saved_at });
        }
        recent.sort_by(|a, b| {
            b.saved_at
                .cmp(&a.saved_at)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(recent)
    }
}

/// The project a file of the projects folder belongs to; `None` when the store would not
/// have given a file that name.
fn project_name(file_name: &str) -> Option<String> {
    let escaped = file_name.strip_suffix(".json")?;
    let mut parts = escaped.split('%');
    let mut name = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (hex, plain) = part.split_at_checked(2)?;
        name.push(u8::from_str_radix(hex, 16).ok()?);
        name.extend_from_slice(plain.as_bytes());
    }
    let name = String::from_utf8(name).ok()?;
    // Escaping it again tells apart names the store never writes, such as `Shop.json`.
    (json_file::escape(&name) == escaped).then_some(name)
}
