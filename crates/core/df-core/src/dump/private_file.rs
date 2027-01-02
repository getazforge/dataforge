//! What a tool is handed in a file instead of on its command line.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A file only its owner can read; removed when dropped, so when the run ends, fails or is
/// abandoned.
pub(super) struct PrivateFile {
    pub(super) path: PathBuf,
}

impl PrivateFile {
    /// `name` ends the file's name, and says what it is for.
    pub(super) fn create(name: &str, contents: &str) -> std::io::Result<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "dataforge-{}-{}-{nanos}-{name}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        // Never follows or reuses a file someone else put there.
        let mut file = forge_files::create_file(&path)?;
        let guard = Self { path };
        file.write_all(contents.as_bytes())?;
        Ok(guard)
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_file(&self.path) {
            tracing::warn!(path = %self.path.display(), %err, "could not remove a tool's file");
        }
    }
}
