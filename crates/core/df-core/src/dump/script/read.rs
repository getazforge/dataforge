//! A script read line by line before a tool runs it, and what was found in it.

use std::path::Path;

use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::stamp::Stamp;
use crate::CoreError;

const BUFFER: usize = 1 << 20;

/// A script that was read to its end and may be handed to its tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    found: Found,
    /// Of the file as it was read; `None` when it was missing.
    stamp: Option<Stamp>,
}

impl Script {
    /// The databases it runs in when the tool is started on `chosen`: each once, in order
    /// and the last one last.
    pub fn databases<'a>(&'a self, chosen: &'a str) -> Vec<&'a str> {
        self.found.databases(chosen)
    }

    /// Fails unless `path` is still the file that was read.
    pub(in crate::dump) fn check_unchanged(&self, path: &Path) -> Result<(), CoreError> {
        let found = std::fs::metadata(path).ok();
        if found.as_ref().map(Stamp::of) == self.stamp {
            return Ok(());
        }
        Err(CoreError::ScriptChanged(path.to_owned()))
    }
}

/// Where a script goes, as its lines are read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::dump) struct Found {
    /// Those switched to, each once and the last one last.
    pub databases: Vec<String>,
    /// A statement that may store something began before the first switch.
    pub runs_first: bool,
}

impl Found {
    /// See [`Script::databases`].
    pub fn databases<'a>(&'a self, chosen: &'a str) -> Vec<&'a str> {
        let mut databases: Vec<&str> = self.databases.iter().map(String::as_str).collect();
        if databases.is_empty() || (self.runs_first && !databases.contains(&chosen)) {
            databases.insert(0, chosen);
        }
        databases
    }

    pub fn switch(&mut self, database: &str) {
        self.databases.retain(|known| known != database);
        self.databases.push(database.to_owned());
    }

    /// Notes a statement that begins while still in the database the tool was started on.
    pub fn begin(&mut self) {
        self.runs_first |= self.databases.is_empty();
    }
}

/// What reads the lines of one tool's scripts.
pub(in crate::dump) trait Lines: Default {
    /// `text` is line `number`, without its line feed.
    fn take_line(&mut self, number: u64, text: &[u8]) -> Result<(), CoreError>;

    /// What was found, once line `number` was the last.
    fn end(self, number: u64) -> Result<Found, CoreError>;
}

/// Reads `path` to its end, one line at a time.
pub(in crate::dump) async fn read_lines<L: Lines>(path: &Path) -> Result<Script, CoreError> {
    // Taken before the first line, so a change while it is read counts too.
    let found = match tokio::fs::metadata(path).await {
        // The restore itself says that it is missing.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Script {
                found: Found::default(),
                stamp: None,
            });
        }
        // A pipe would give the tool something else than what was read here.
        Ok(found) if !found.is_file() => {
            let message = format!("{} is not a file", path.display());
            return Err(std::io::Error::other(message).into());
        }
        found => found?,
    };
    let mut lines = BufReader::with_capacity(BUFFER, File::open(path).await?);
    let mut scanner = L::default();
    let mut text = Vec::new();
    let mut number = 0;
    while lines.read_until(b'\n', &mut text).await? > 0 {
        number += 1;
        // Not a plain script: `psql`, for one, would drop part of the line after it.
        if text.contains(&0) {
            let reason = "not text, so this is not a plain script".to_owned();
            return Err(CoreError::MalformedFile {
                line: number,
                reason,
            });
        }
        scanner.take_line(number, text.strip_suffix(b"\n").unwrap_or(&text))?;
        text.clear();
    }
    Ok(Script {
        found: scanner.end(number)?,
        stamp: Some(Stamp::of(&found)),
    })
}
