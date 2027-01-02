//! The file a dump or an export writes: the chosen one is replaced only by a whole one.

use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use crate::json_file::temporary_beside;

/// Where to write: a new file beside the chosen one, which takes its place when it is
/// kept and is removed otherwise. What is not a file, such as a pipe or a
/// device, holds nothing to keep and is written as it is.
#[derive(Debug)]
pub struct Output {
    target: PathBuf,
    /// The new file, until it replaces the target or has to stay.
    new: Option<PathBuf>,
}

impl Output {
    pub fn create(chosen: &Path) -> io::Result<Self> {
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

    /// Writes all of `content` to the chosen file, on a thread that may wait.
    pub fn write(chosen: &Path, content: &[u8]) -> io::Result<()> {
        let output = Self::create(chosen)?;
        std::fs::write(output.path(), content)?;
        output.keep_blocking()
    }

    /// The file that is to replace the chosen one, when there is one.
    pub(super) fn new_file(&self) -> Option<&Path> {
        self.new.as_deref()
    }

    /// The file to write.
    pub fn path(&self) -> &Path {
        self.new.as_deref().unwrap_or(&self.target)
    }

    /// Puts the whole file in the chosen file's place. When that fails, the new file
    /// stays and the error names it.
    pub async fn keep(self) -> io::Result<()> {
        // On disk before the old file goes.
        let synced = async {
            if let Some(new) = &self.new {
                let file = tokio::fs::File::options().write(true).open(new).await?;
                file.sync_all().await?;
            }
            Ok(())
        }
        .await;
        self.replace(synced)
    }

    /// [`Self::keep`] on a thread that may wait, without a runtime.
    pub fn keep_blocking(self) -> io::Result<()> {
        let synced = self.new.as_ref().map_or(Ok(()), |new| {
            File::options().write(true).open(new)?.sync_all()
        });
        self.replace(synced)
    }

    fn replace(mut self, synced: io::Result<()>) -> io::Result<()> {
        // From here on the new file stays, whatever happens.
        let Some(new) = self.new.take() else {
            return synced;
        };
        synced
            .and_then(|()| std::fs::rename(&new, &self.target))
            .map_err(|err| {
                let message = format!(
                    "could not replace {}: {err}; the finished file is in {}",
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
            tracing::warn!(path = %new.display(), %err, "could not remove an unfinished file");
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
