//! Tells whether a file is still the one that was read, without reading it again.

use std::fs::Metadata;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    /// The device, the file and when its state last changed, which no program can set back.
    #[cfg(unix)]
    inode: [i64; 4],
}

impl Stamp {
    pub fn of(file: &Metadata) -> Self {
        Self {
            length: file.len(),
            modified: file.modified().ok(),
            created: file.created().ok(),
            #[cfg(unix)]
            inode: {
                use std::os::unix::fs::MetadataExt;
                let (device, inode) = (file.dev().cast_signed(), file.ino().cast_signed());
                [device, inode, file.ctime(), file.ctime_nsec()]
            },
        }
    }
}
