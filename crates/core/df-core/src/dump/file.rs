//! The file a dump writes, which is kept only once it is whole.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Removes what a failed or stopped dump wrote: it would look like a whole one. A file
/// that was there before and that the tool never touched stays.
pub(super) struct Unfinished {
    path: PathBuf,
    before: Option<Stamp>,
    whole: bool,
}

type Stamp = (u64, SystemTime);

impl Unfinished {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            before: stamp(path),
            whole: false,
        }
    }

    pub(super) fn keep(mut self) {
        self.whole = true;
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.whole {
            return;
        }
        let now = stamp(&self.path);
        if now.is_some()
            && now != self.before
            && let Err(err) = std::fs::remove_file(&self.path)
        {
            tracing::warn!(path = %self.path.display(), %err, "could not remove an unfinished dump");
        }
    }
}

/// `None` for what is not a file.
fn stamp(path: &Path) -> Option<Stamp> {
    let found = std::fs::metadata(path)
        .ok()
        .filter(|found| found.is_file())?;
    Some((found.len(), found.modified().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_an_unfinished_dump_wrote_is_removed() {
        let path = std::env::temp_dir().join(format!("df-unfinished-{}", std::process::id()));
        let write = |text: &str| std::fs::write(&path, text).expect("a writable folder");

        let dump = Unfinished::new(&path);
        write("part");
        drop(dump);
        assert!(!path.exists());

        write("older dump");
        drop(Unfinished::new(&path));
        assert!(path.exists(), "the tool never touched it");

        let dump = Unfinished::new(&path);
        write("whole");
        dump.keep();
        assert!(path.exists());

        let dump = Unfinished::new(&path);
        write("part again");
        drop(dump);
        assert!(!path.exists());
    }
}
