use std::fs;

use super::*;

/// An empty folder of the test's own.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("df-dump-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a writable temporary directory");
    folder
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).expect("the test's folder");
    let mut names: Vec<String> = entries
        .map(|entry| entry.expect("readable").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).expect("a writable file");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("a readable file")
}

#[tokio::test]
async fn only_a_dump_that_is_kept_replaces_the_file() {
    let folder = folder("replace");
    let chosen = folder.join("out.sql");

    let output = Output::create(&chosen).expect("a new file");
    write(output.path(), "part");
    drop(output);
    assert!(names(&folder).is_empty());

    write(&chosen, "older dump");
    let output = Output::create(&chosen).expect("a new file");
    let other = Output::create(&chosen).expect("a second new file");
    assert_ne!(output.path(), other.path());
    write(output.path(), "part");
    drop(output);
    drop(other);
    assert_eq!(read(&chosen), "older dump");
    assert_eq!(names(&folder), ["out.sql"]);

    let output = Output::create(&chosen).expect("a new file");
    write(output.path(), "whole");
    output.keep().await.expect("replaced");
    assert_eq!(read(&chosen), "whole");
    assert_eq!(names(&folder), ["out.sql"]);

    let output = Output::create(&chosen).expect("a new file");
    write(output.path(), "newer");
    output.keep_blocking().expect("replaced");
    assert_eq!(read(&chosen), "newer");
    assert_eq!(names(&folder), ["out.sql"]);
    fs::remove_dir_all(folder).expect("removable");
}

#[tokio::test]
async fn a_dump_that_cannot_take_its_place_stays_and_is_named() {
    let folder = folder("stays");
    let chosen = folder.join("out.sql");
    let output = Output::create(&chosen).expect("a new file");
    let new = output.path().to_owned();
    write(&new, "whole");
    // Nothing can be renamed over a folder that holds something.
    fs::create_dir_all(chosen.join("inside")).expect("a writable folder");

    let error = output.keep().await.expect_err("the folder is in the way");
    let named = new.display().to_string();
    assert!(error.to_string().contains(&named), "{error}");
    assert_eq!(read(&new), "whole");
    fs::remove_dir_all(folder).expect("removable");
}

#[test]
fn what_is_not_a_file_is_written_as_it_is() {
    let folder = folder("direct");
    let output = Output::create(&folder).expect("nothing to create");
    assert_eq!(output.path(), folder);
    drop(output);
    assert!(folder.exists());
    fs::remove_dir_all(folder).expect("removable");
}

#[cfg(unix)]
#[tokio::test]
async fn replacing_keeps_the_access_and_the_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    let folder = folder("access");
    let (real, link) = (folder.join("real.sql"), folder.join("link.sql"));
    write(&real, "older dump");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).expect("the test's file");
    symlink(&real, &link).expect("a writable folder");

    let output = Output::create(&link).expect("a new file");
    assert_eq!(mode(output.path()), 0o640);
    write(output.path(), "whole");
    output.keep().await.expect("replaced");
    assert!(link.is_symlink());
    assert_eq!(read(&real), "whole");
    assert_eq!(mode(&real), 0o640);

    // A dump file that did not exist is made as any other file is.
    let (plain, chosen) = (folder.join("plain"), folder.join("new.sql"));
    write(&plain, "");
    let output = Output::create(&chosen).expect("a new file");
    assert_eq!(mode(output.path()), mode(&plain));
    drop(output);

    fs::set_permissions(&real, fs::Permissions::from_mode(0o400)).expect("the test's file");
    // Root may write it all the same.
    if File::options().write(true).open(&real).is_err() {
        assert!(Output::create(&real).is_err());
        assert_eq!(names(&folder), ["link.sql", "plain", "real.sql"]);
    }
    fs::remove_dir_all(folder).expect("removable");
}
