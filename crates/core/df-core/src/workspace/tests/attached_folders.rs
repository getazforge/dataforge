use std::fs;

use super::*;
use crate::workspace::{QueryFileStore, read_folder};

#[test]
fn a_folder_is_attached_once_and_detached_without_touching_it() {
    let config = Folder::new("attach");
    let disk = Folder::new("attach-disk");
    let scripts = disk.0.join("scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("a.sql"), "select 1").unwrap();
    let store = config.open();

    let real = store.attach_folder("p", &scripts).unwrap();
    store.attach_folder("p", &scripts.join(".")).unwrap();
    assert_eq!(
        config.open().load_attached_folders("p").unwrap(),
        std::slice::from_ref(&real)
    );
    // Saving something else keeps it.
    store.save("p", &[]).unwrap();
    assert_eq!(
        store.load_attached_folders("p").unwrap(),
        std::slice::from_ref(&real)
    );

    store.detach_folder("p", &real).unwrap();
    assert!(store.load_attached_folders("p").unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(scripts.join("a.sql")).unwrap(),
        "select 1"
    );
}

#[test]
fn only_a_folder_that_is_there_is_attached() {
    let config = Folder::new("attach-not");
    let disk = Folder::new("attach-not-disk");
    fs::create_dir_all(&disk.0).unwrap();
    fs::write(disk.0.join("a.sql"), "").unwrap();
    let store = config.open();

    for path in [disk.0.join("a.sql"), disk.0.join("gone")] {
        assert!(store.attach_folder("p", &path).is_err());
    }
    assert!(store.load_attached_folders("p").unwrap().is_empty());
}

#[test]
fn a_workspace_saved_without_the_field_has_no_attached_folders() {
    let config = Folder::new("attach-older");
    fs::create_dir_all(config.0.join("projects")).unwrap();
    fs::write(config.0.join("projects/p.json"), r#"{"tabs":[]}"#).unwrap();

    assert!(config.open().load_attached_folders("p").unwrap().is_empty());
}

#[test]
fn a_folder_is_read_one_level_without_hidden_entries_or_links() {
    let disk = Folder::new("attach-read");
    let root = &disk.0;
    for folder in ["b/deep", ".git"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for file in ["Z.SQL", "a.sql", "notes.txt", ".hidden.sql", "b/inner.sql"] {
        fs::write(root.join(file), "").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("b"), root.join("linked")).unwrap();

    let found = read_folder(root).unwrap();

    assert_eq!(found.folders, [root.join("b")]);
    let names: Vec<_> = found.files.iter().map(|file| file.name()).collect();
    assert_eq!(names, ["a.sql", "Z.SQL"]);
    assert_eq!(found.files[0].data_source(), "");
    assert!(read_folder(&root.join("gone")).is_err());
}

#[test]
fn a_file_of_an_attached_folder_is_written_where_it_is() {
    let config = Folder::new("attach-write");
    let disk = Folder::new("attach-write-disk");
    fs::create_dir_all(&disk.0).unwrap();
    let path = disk.0.join("run.sql");
    fs::write(&path, "one").unwrap();
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o754)).unwrap();
        || fs::metadata(&path).unwrap().permissions().mode() & 0o777
    };
    let store = QueryFileStore::new(&config.0, "p");
    let file = read_folder(&disk.0).unwrap().files.remove(0);

    store.save(&file, "one", "two").unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), "two");
    assert_eq!(store.path(&file).unwrap(), path);
    #[cfg(unix)]
    assert_eq!(mode(), 0o754);
    store.set_dialect(&file, df_sql::Dialect::Postgres).unwrap();
    assert_eq!(store.dialect(&file), Some(df_sql::Dialect::Postgres));
}
