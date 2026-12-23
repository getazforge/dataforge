//! The JSON files of the configuration folder: how one is named after something the
//! user typed, and how it is replaced.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

/// `name` as part of a file name. Anything but lowercase letters, digits, `-` and `_`
/// is escaped, so that no name leaves its directory and two names that differ only in
/// case stay apart on file systems that ignore it.
pub(crate) fn escape(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => char::from(byte).to_string(),
            _ => format!("%{byte:02x}"),
        })
        .collect()
}

/// Replaces the file whole: it is written beside the old one and renamed over it, so a
/// crash leaves one or the other. Missing directories are created.
pub(crate) fn replace(path: &Path, content: &impl Serialize) -> io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);

    // Unique among this process's writes and other processes'.
    let temporary = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let write = || -> io::Result<()> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let mut out = fs::File::create_new(&temporary)?;
        serde_json::to_writer_pretty(&mut out, content)?;
        out.write_all(b"\n")?;
        out.sync_all()?;
        fs::rename(&temporary, path)
    };
    write().inspect_err(|_| {
        // The write already failed; a leftover temporary file is never read.
        let _ = fs::remove_file(&temporary);
    })
}
