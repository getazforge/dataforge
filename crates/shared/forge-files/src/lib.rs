//! Files and folders that, on Unix, only their owner can read. Elsewhere they take the
//! permissions of the folder they are in, which in a user's profile are the user's own.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::path::Path;

/// Creates `directory` and the parents it lacks, for the current user only. One that
/// exists keeps its permissions.
pub fn create_dir(directory: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

/// [`create_dir`], and leaves `directory` to the current user also when it existed.
pub fn make_private_dir(directory: &Path) -> io::Result<()> {
    create_dir(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Creates the file, to write to it, for the current user only. Fails when something has
/// its name, a link included.
pub fn create_file(path: &Path) -> io::Result<File> {
    let mut open = OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(path)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn what_is_created_is_private() {
        let root = std::env::temp_dir().join(format!("forge-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let nested = root.join("one/two");
        create_dir(&nested).unwrap();
        for directory in [&root, &root.join("one"), &nested] {
            assert_eq!(mode(directory), 0o700, "{}", directory.display());
        }

        let file = nested.join("file");
        create_file(&file).unwrap();
        assert_eq!(mode(&file), 0o600);
        assert!(create_file(&file).is_err());

        fs::set_permissions(&nested, Permissions::from_mode(0o755)).unwrap();
        create_dir(&nested).unwrap();
        assert_eq!(mode(&nested), 0o755);
        make_private_dir(&nested).unwrap();
        assert_eq!(mode(&nested), 0o700);
        fs::remove_dir_all(root).unwrap();
    }
}
