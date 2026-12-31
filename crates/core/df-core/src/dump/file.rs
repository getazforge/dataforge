//! The file a dump writes: the chosen one is replaced only by a whole dump.

use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use crate::json_file::temporary_beside;

/// Where the tool writes: a new file beside the chosen one, which takes its place when
/// the dump is kept and is removed otherwise. What is not a file, such as a pipe or a
/// device, holds nothing to keep and is written as it is.
pub(super) struct Output {
    target: PathBuf,
    /// The new file, until it replaces the target or has to stay.
    new: Option<PathBuf>,
}

impl Output {
    pub(super) fn create(chosen: &Path) -> io::Result<Self> {
        Self::beside(chosen).map_err(|err| {
            let message = format!("could not write {}: {err}", chosen.display());
            io::Error::new(err.kind(), message)
        })
    }

    fn beside(chosen: &Path) -> io::Result<Self> {
        // A link stays one: what it leads to is what gets replaced.
        let target = match chosen.canonicalize() {
            Ok(real) if chosen.is_symlink() => real,
            _ => chosen.to_owned(),
        };
        let old = match std::fs::metadata(&target) {
            Ok(found) => Some(found),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        if old.as_ref().is_some_and(|old| !old.is_file()) {
            return Ok(Self { target, new: None });
        }
        if old.is_some() {
            // Renaming over a file does not ask whether it may be written.
            File::options().write(true).open(&target)?;
        }
        let (new, file) = loop {
            let new = temporary_beside(&target);
            let created = match old {
                // Private until it is given the old file's permissions.
                Some(_) => forge_files::create_file(&new),
                None => File::options().write(true).create_new(true).open(&new),
            };
            match created {
                // Left by an earlier process with this one's id.
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                created => break (new, created?),
            }
        };
        let output = Self {
            target,
            new: Some(new),
        };
        if let Some(old) = old {
            keep_access(&file, &old)?;
        }
        Ok(output)
    }

    /// The file that is to replace the chosen one, when there is one.
    pub(super) fn new_file(&self) -> Option<&Path> {
        self.new.as_deref()
    }

    /// The file the tool is to write.
    pub(super) fn path(&self) -> &Path {
        self.new.as_deref().unwrap_or(&self.target)
    }

    /// Puts the whole dump in the chosen file's place. When that fails, the new file
    /// stays and the error names it.
    pub(super) async fn keep(mut self) -> io::Result<()> {
        let Some(new) = self.new.clone() else {
            return Ok(());
        };
        // On disk before the old file goes.
        let synced = async {
            let file = tokio::fs::File::options().write(true).open(&new).await?;
            file.sync_all().await
        }
        .await;
        // From here on the new file stays, whatever happens.
        self.new = None;
        synced
            .and_then(|()| std::fs::rename(&new, &self.target))
            .map_err(|err| {
                let message = format!(
                    "could not replace {}: {err}; the finished dump is in {}",
                    self.target.display(),
                    new.display()
                );
                io::Error::new(err.kind(), message)
            })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(new) = &self.new
            && let Err(err) = std::fs::remove_file(new)
        {
            tracing::warn!(path = %new.display(), %err, "could not remove an unfinished dump");
        }
    }
}

/// Gives the new file the old one's permissions and group.
#[cfg(unix)]
fn keep_access(new: &File, old: &Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
    let mut mode = old.mode() & 0o777;
    // Another group must not get what the old one had.
    if fchown(new, None, Some(old.gid())).is_err() {
        mode &= !0o070;
    }
    new.set_permissions(std::fs::Permissions::from_mode(mode))
}

/// Elsewhere the folder decides who can read a file.
#[cfg(not(unix))]
fn keep_access(_: &File, _: &Metadata) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
