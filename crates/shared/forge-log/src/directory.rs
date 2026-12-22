use std::fs;
use std::io;
use std::path::Path;

/// Creates `directory` and, on Unix, leaves it accessible to the current user only,
/// also when it already existed.
pub(crate) fn create_private(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn new_and_existing_directories_are_private() {
        let root = std::env::temp_dir().join(format!("forge-log-test-{}", std::process::id()));
        let existing = root.join("existing");
        fs::create_dir_all(&existing).unwrap();
        fs::set_permissions(&existing, fs::Permissions::from_mode(0o755)).unwrap();
        for directory in [existing, root.join("new")] {
            create_private(&directory).unwrap();
            let mode = fs::metadata(&directory).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", directory.display());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
