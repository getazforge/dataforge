use std::fs;
use std::path::{Path, PathBuf};

use df_driver_api::Engine;

use super::{FileError, SQLITE_HEADER, draft_from_file};

/// A directory of its own for one test, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        // Beside the test binary, so on disk and inside the build output.
        let binary = std::env::current_exe().expect("the test binary has a path");
        let dir = binary.with_file_name(format!("from-file-{}-{test}", std::process::id()));
        fs::create_dir(&dir).expect("the directory is new");
        Self(dir)
    }

    fn file(&self, name: impl AsRef<Path>, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).expect("the file is written");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Nothing to do about a failure while a test is ending.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn offers_a_draft_only_for_the_sqlite_header() {
    let scratch = Scratch::new("header");
    let database = [SQLITE_HEADER.as_slice(), &[0; 84]].concat();
    let table: [(&str, &[u8], Option<&str>); 7] = [
        ("shop.sqlite", &database, Some("shop")),
        ("shop.db", &database, Some("shop")),
        ("shop", &database, Some("shop")),
        ("my.shop.sqlite3", &database, Some("my.shop")),
        ("truncated.sqlite", &SQLITE_HEADER[..15], None),
        ("empty.sqlite", b"", None),
        ("text.sqlite", b"a list of things to buy\n", None),
    ];
    for (file, content, name) in table {
        let path = scratch.file(file, content);
        let draft = draft_from_file(&path, &[]).expect("the file is readable");
        assert_eq!(draft.map(|draft| draft.name).as_deref(), name, "{file}");
    }
}

#[test]
fn fills_in_the_engine_and_the_path_alone() {
    let scratch = Scratch::new("fields");
    let path = scratch.file("shop.sqlite", SQLITE_HEADER);
    let draft = draft_from_file(&path, &[])
        .expect("the file is readable")
        .expect("the file is a database");
    assert_eq!(draft.fields.engine, Engine::Sqlite);
    assert_eq!(Some(draft.fields.path.as_str()), path.to_str());
    assert_eq!(draft.fields.database, "");
    assert_eq!(draft.fields.user, None);
    assert_eq!(draft.fields.to_url(), None);
    assert!(!draft.read_only);
}

#[test]
fn takes_the_first_free_suffix_of_the_stem() {
    let scratch = Scratch::new("suffix");
    let path = scratch.file("shop.sqlite", SQLITE_HEADER);
    let table: [(&[&str], &str); 3] = [
        (&["shop.sqlite"], "shop"),
        (&["shop"], "shop [2]"),
        (&["shop", "shop [2]"], "shop [3]"),
    ];
    for (taken, expected) in table {
        let draft = draft_from_file(&path, taken).expect("the file is readable");
        assert_eq!(
            draft.map(|draft| draft.name).as_deref(),
            Some(expected),
            "{taken:?}"
        );
    }
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_naming_it() {
    let scratch = Scratch::new("unreadable");
    // A file that is not there, and a directory.
    for path in [scratch.0.join("missing.sqlite"), scratch.0.clone()] {
        let error = draft_from_file(&path, &[]).expect_err("nothing to read");
        assert!(matches!(error, FileError::Read { .. }), "{error:?}");
        assert!(
            error.to_string().contains(&path.display().to_string()),
            "{error}"
        );
    }
}

// APFS refuses file names that are not UTF-8, so on macOS such a path cannot exist.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_database_whose_path_is_not_text_is_an_error() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scratch = Scratch::new("encoding");
    let path = scratch.file(OsStr::from_bytes(b"shop\xff.sqlite"), SQLITE_HEADER);
    assert!(matches!(
        draft_from_file(&path, &[]),
        Err(FileError::NotUtf8(_))
    ));
}
