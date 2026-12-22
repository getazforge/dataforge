//! The case's `<sandbox>`: a directory of its own beside the running binary, so on disk
//! inside the build output, removed when dropped.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// The size of the one page of the database, in bytes.
const PAGE: u16 = 4096;

pub struct Sandbox(PathBuf);

impl Sandbox {
    pub fn new() -> Result<Self> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let binary = std::env::current_exe()?;
        let dir = binary.with_file_name(format!("sandbox-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        Ok(Self(dir))
    }

    pub fn file(&self, name: &str, content: &[u8]) -> Result<PathBuf> {
        let path = self.0.join(name);
        fs::write(&path, content).with_context(|| format!("cannot write {}", path.display()))?;
        Ok(path)
    }

    /// A valid SQLite database with no tables.
    pub fn sqlite_database(&self, name: &str) -> Result<PathBuf> {
        self.file(name, &empty_database())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0) {
            eprintln!("cannot remove {}: {err}", self.0.display());
        }
    }
}

/// One page: the 100-byte database header, then an empty table b-tree for the schema.
/// The offsets are those of <https://www.sqlite.org/fileformat2.html>.
fn empty_database() -> Vec<u8> {
    let mut page = vec![0; usize::from(PAGE)];
    let mut put = |at: usize, bytes: &[u8]| page[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"SQLite format 3\0");
    put(16, &PAGE.to_be_bytes());
    // Write and read versions, reserved space, payload fractions.
    put(18, &[1, 1, 0, 64, 32, 32]);
    // Change counter, size in pages, schema format, UTF-8, version-valid-for.
    for (at, value) in [(24, 1_u32), (28, 1), (44, 4), (56, 1), (92, 1)] {
        put(at, &value.to_be_bytes());
    }
    // A leaf table page with no cells, its content area starting at the page's end.
    put(100, &[0x0d]);
    put(105, &PAGE.to_be_bytes());
    page
}
