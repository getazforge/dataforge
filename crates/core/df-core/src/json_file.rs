//! The files of the configuration folder: how one is named after something the user typed,
//! and how it is replaced.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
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

/// The name [`escape`] made `escaped` of; `None` when it would not have.
pub(crate) fn unescape(escaped: &str) -> Option<String> {
    let mut parts = escaped.split('%');
    let mut name = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (hex, plain) = part.split_at_checked(2)?;
        name.push(u8::from_str_radix(hex, 16).ok()?);
        name.extend_from_slice(plain.as_bytes());
    }
    let name = String::from_utf8(name).ok()?;
    // Escaping it again tells apart names never written here, such as `Shop`.
    (escape(&name) == escaped).then_some(name)
}

/// A name beside `path` for the file that is to replace it, unique among this process's
/// writes and other processes'.
pub(crate) fn temporary_beside(path: &Path) -> PathBuf {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Replaces the JSON file whole, as [`replace_with`] does.
pub(crate) fn replace(path: &Path, content: &impl Serialize) -> io::Result<()> {
    replace_with(path, |out| {
        serde_json::to_writer_pretty(&mut *out, content)?;
        out.write_all(b"\n")
    })
}

/// Replaces the file whole with what `fill` writes: it is written beside the old one and
/// renamed over it, so a crash leaves one or the other. Only the current user can read it and the
/// directories created for it.
pub(crate) fn replace_with(
    path: &Path,
    fill: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let temporary = temporary_beside(path);
    let write = || -> io::Result<()> {
        if let Some(directory) = path.parent() {
            forge_files::create_dir(directory)?;
        }
        let mut out = forge_files::create_file(&temporary)?;
        fill(&mut out)?;
        out.sync_all()?;
        fs::rename(&temporary, path)
    };
    write().inspect_err(|_| {
        // The write already failed; a leftover temporary file is never read.
        let _ = fs::remove_file(&temporary);
    })
}
