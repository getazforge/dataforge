use std::fs;

use df_sql::Dialect;

use super::{QueryFile, QueryFileError, QueryFileStore};
use crate::workspace::tests::Folder;

const PROJECT: &str = "shop / año";
const SOURCE: &str = "../PG a";

fn store(folder: &Folder) -> QueryFileStore {
    QueryFileStore::new(&folder.0, PROJECT)
}

/// Each data source with the names of its files.
fn listed(store: &QueryFileStore) -> Vec<(String, Vec<String>)> {
    let names = |files: Vec<QueryFile>| files.iter().map(|file| file.name.clone()).collect();
    let folders = store.list().unwrap().into_iter();
    folders
        .map(|folder| (folder.data_source, names(folder.files)))
        .collect()
}

fn group(data_source: &str, files: &[&str]) -> (String, Vec<String>) {
    let files = files.iter().map(|&name| name.to_owned()).collect();
    (data_source.to_owned(), files)
}

#[test]
fn a_project_without_files_lists_none_and_makes_no_folder() {
    let folder = Folder::new("files-none");

    assert_eq!(listed(&store(&folder)), []);
    assert!(!folder.0.exists());
}

#[test]
fn files_are_created_under_free_names_in_a_folder_per_data_source() {
    let folder = Folder::new("files-create");
    let store = store(&folder);

    let first = store.create(SOURCE).unwrap();
    store.create(SOURCE).unwrap();
    store.create("shop").unwrap();
    store.delete(&first).unwrap();
    let again = store.create(SOURCE).unwrap();

    assert_eq!(again, first);
    assert_eq!(again.data_source(), SOURCE);
    assert_eq!(
        listed(&store),
        [
            group(SOURCE, &["query_1.sql", "query_2.sql"]),
            group("shop", &["query_1.sql"]),
        ]
    );
    let path = store.path(&first).unwrap();
    assert!(path.starts_with(folder.0.join("queries")), "{path:?}");
    // No name leaves its folder, nor adds one.
    let depth = path.strip_prefix(folder.0.join("queries")).unwrap();
    assert_eq!(depth.components().count(), 3);
}

#[test]
fn files_dropped_in_by_hand_are_listed_and_others_are_not() {
    let folder = Folder::new("files-by-hand");
    let store = store(&folder);
    fs::create_dir_all(store.directory.join("By Hand/nested.sql")).unwrap();
    for name in [
        "By Hand/report.SQL",
        "By Hand/Archive.sql",
        "By Hand/notes.txt",
        "By Hand/ñ",
        "loose.sql",
    ] {
        fs::write(store.directory.join(name), "select 1").unwrap();
    }

    assert_eq!(
        listed(&store),
        [
            group("", &["loose.sql"]),
            group("By Hand", &["Archive.sql", "report.SQL"]),
        ]
    );
    for file in store
        .list()
        .unwrap()
        .iter()
        .flat_map(|folder| &folder.files)
    {
        assert_eq!(store.read(file).unwrap(), "select 1");
    }
}

#[test]
fn saving_writes_the_text_as_it_is_and_leaves_nothing_beside_it() {
    const TEXT: &str = "select 'año';\r\n\n";
    let folder = Folder::new("files-save");
    let store = store(&folder);
    let file = store.create("shop").unwrap();

    store.save(&file, "", TEXT).unwrap();

    let path = store.path(&file).unwrap();
    assert_eq!(fs::read(&path).unwrap(), TEXT.as_bytes());
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn a_file_changed_or_deleted_meanwhile_is_not_saved_over() {
    let folder = Folder::new("files-changed");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    let path = store.path(&file).unwrap();

    fs::write(&path, "theirs").unwrap();
    let refused = store.save(&file, "", "mine");
    assert!(matches!(refused, Err(QueryFileError::Changed(name)) if name == "query_1.sql"));
    assert_eq!(store.read(&file).unwrap(), "theirs");
    // Both wrote the same.
    store.save(&file, "", "theirs").unwrap();

    fs::remove_file(&path).unwrap();
    let refused = store.save(&file, "theirs", "mine");
    assert!(matches!(refused, Err(QueryFileError::Changed(_))));
    assert!(!path.exists());

    store.overwrite(&file, "mine").unwrap();
    assert_eq!(store.read(&file).unwrap(), "mine");
}

#[test]
fn renaming_keeps_the_ending_and_the_text() {
    let folder = Folder::new("files-rename");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    store.save(&file, "", "select 1").unwrap();

    let renamed = store.rename(&file, " top customers ").unwrap();
    assert_eq!(renamed.name(), "top customers.sql");
    assert_eq!(store.read(&renamed).unwrap(), "select 1");
    assert!(store.read(&file).unwrap_err().is_missing());

    let renamed = store.rename(&renamed, "v1.2.sql").unwrap();
    assert_eq!(renamed.name(), "v1.2.sql");
    assert_eq!(store.rename(&renamed, "v1.2").unwrap(), renamed);
}

#[test]
fn renaming_refuses_a_taken_an_empty_and_an_escaping_name() {
    let folder = Folder::new("files-rename-refused");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    let other = store.create("shop").unwrap();
    store.save(&other, "", "select 2").unwrap();

    assert!(matches!(
        store.rename(&file, "query_2"),
        Err(QueryFileError::NameTaken(name)) if name == "query_2.sql"
    ));
    for empty in ["", "  ", ".sql"] {
        let refused = store.rename(&file, empty);
        assert!(matches!(refused, Err(QueryFileError::EmptyName)), "{empty}");
    }
    for outside in ["../up", "a/b", "a\\b", "/root", "a\0b"] {
        let refused = store.rename(&file, outside);
        assert!(
            matches!(refused, Err(QueryFileError::InvalidName(_))),
            "{outside}"
        );
    }
    assert_eq!(
        listed(&store),
        [group("shop", &["query_1.sql", "query_2.sql"])]
    );
    assert_eq!(store.read(&other).unwrap(), "select 2");
}

#[test]
fn the_dialect_chosen_for_a_file_stays_with_it() {
    let folder = Folder::new("files-dialect");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    let other = store.create(SOURCE).unwrap();
    assert_eq!(store.dialect(&file), None);

    store.set_dialect(&file, Dialect::Sqlite).unwrap();
    store.set_dialect(&file, Dialect::MySql).unwrap();
    assert_eq!(store.dialect(&file), Some(Dialect::MySql));
    assert_eq!(store.dialect(&other), None, "of the same name elsewhere");
    assert_eq!(store.read(&file).unwrap(), "");
    assert_eq!(
        listed(&store),
        [
            group(SOURCE, &["query_1.sql"]),
            group("shop", &["query_1.sql"]),
        ]
    );

    let renamed = store.rename(&file, "top").unwrap();
    assert_eq!(store.dialect(&renamed), Some(Dialect::MySql));
    assert_eq!(store.dialect(&file), None);

    store.delete(&renamed).unwrap();
    assert_eq!(store.dialect(&renamed), None);
}

#[test]
fn a_name_does_not_keep_the_dialect_of_a_file_deleted_by_hand() {
    let folder = Folder::new("files-dialect-stale");
    let store = store(&folder);
    let gone = store.create("shop").unwrap();
    store.set_dialect(&gone, Dialect::MySql).unwrap();
    fs::remove_file(store.path(&gone).unwrap()).unwrap();

    let again = store.create("shop").unwrap();
    assert_eq!(again, gone);
    assert_eq!(store.dialect(&again), None);

    let other = store.create("shop").unwrap();
    store.set_dialect(&again, Dialect::MySql).unwrap();
    fs::remove_file(store.path(&again).unwrap()).unwrap();
    assert_eq!(store.rename(&other, "query_1").unwrap(), again);
    assert_eq!(store.dialect(&again), None);
}

#[test]
fn damaged_dialects_are_none_until_one_is_chosen() {
    let folder = Folder::new("files-dialect-damaged");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    fs::write(store.directory.join("dialects.json"), "{\"shop/").unwrap();

    assert_eq!(store.dialect(&file), None);
    store.set_dialect(&file, Dialect::MySql).unwrap();
    assert_eq!(store.dialect(&file), Some(Dialect::MySql));
}

#[test]
fn a_saved_reference_cannot_lead_outside() {
    let folder = Folder::new("files-reference");
    let store = store(&folder);

    for (folder, name) in [("..", "x.sql"), ("shop", "../x.sql"), ("a/b", "x.sql")] {
        let file = QueryFile {
            directory: None,
            folder: folder.to_owned(),
            name: name.to_owned(),
        };
        let refused = store.read(&file);
        assert!(matches!(refused, Err(QueryFileError::InvalidName(_))));
    }
}

#[cfg(unix)]
#[test]
fn links_are_neither_listed_nor_followed() {
    use std::os::unix::fs::symlink;

    let folder = Folder::new("files-links");
    let store = store(&folder);
    let file = store.create("shop").unwrap();
    let path = store.path(&file).unwrap();
    let outside = folder.0.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.sql"), "secret").unwrap();
    symlink(&outside, store.directory.join("linked")).unwrap();
    fs::remove_file(&path).unwrap();
    symlink(outside.join("secret.sql"), &path).unwrap();

    assert_eq!(listed(&store), []);
    assert!(matches!(store.read(&file), Err(QueryFileError::Link(_))));
    assert!(matches!(
        store.overwrite(&file, "x"),
        Err(QueryFileError::Link(_))
    ));
    assert_eq!(
        fs::read_to_string(outside.join("secret.sql")).unwrap(),
        "secret"
    );
}
