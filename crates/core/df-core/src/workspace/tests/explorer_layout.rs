use super::Folder;
use crate::ObjectKind;
use crate::workspace::{Bookmark, BookmarkedObject, ExplorerLayout, FolderError};

fn folders(layout: &ExplorerLayout) -> Vec<&str> {
    layout.folders().collect()
}

/// `team/reports` holds `sales`, `team` holds `stock`, and `lab` is beside them.
fn arranged() -> ExplorerLayout {
    let mut layout = ExplorerLayout::default();
    layout.place("sales", Some("team/reports")).unwrap();
    layout.place("stock", Some("team")).unwrap();
    layout.create_folder("lab").unwrap();
    layout
}

fn table(data_source: &str) -> Bookmark {
    Bookmark {
        data_source: data_source.into(),
        object: Some(BookmarkedObject {
            schema: "public".into(),
            kind: ObjectKind::Table,
            name: "orders".into(),
        }),
    }
}

#[test]
fn a_path_makes_the_folders_that_hold_it() {
    let layout = arranged();
    assert_eq!(folders(&layout), ["lab", "team", "team/reports"]);
    assert_eq!(layout.folder_of("sales"), Some("team/reports"));
    assert_eq!(layout.folder_of("other"), None);

    let mut layout = ExplorerLayout::default();
    assert_eq!(layout.create_folder(" a // b /"), Ok("a/b".to_owned()));
    assert_eq!(folders(&layout), ["a", "a/b"]);
    assert_eq!(layout.create_folder(" / "), Err(FolderError::EmptyName));
}

#[test]
fn renaming_a_folder_takes_what_it_holds_along() {
    let mut layout = arranged();
    // Its name starts another's.
    layout.create_folder("teams").unwrap();
    layout.rename_folder("team", "work/crew").unwrap();

    let expected = ["lab", "teams", "work", "work/crew", "work/crew/reports"];
    assert_eq!(folders(&layout), expected);
    assert_eq!(layout.folder_of("sales"), Some("work/crew/reports"));
    assert_eq!(layout.folder_of("stock"), Some("work/crew"));
}

#[test]
fn a_rename_that_cannot_be_leaves_everything_as_it_was() {
    let mut layout = arranged();
    for (to, error) in [
        ("lab", FolderError::Taken("lab".into())),
        ("team/reports/old", FolderError::IntoItself("team".into())),
        ("", FolderError::EmptyName),
    ] {
        assert_eq!(layout.rename_folder("team", to), Err(error));
    }
    layout.rename_folder("team", "team").unwrap();
    assert_eq!(layout, arranged());
}

#[test]
fn deleting_a_folder_leaves_what_it_held_where_the_folder_was() {
    let mut layout = arranged();
    layout.delete_folder("team/reports");
    assert_eq!(layout.folder_of("sales"), Some("team"));

    let mut layout = arranged();
    layout.delete_folder("team");
    assert_eq!(folders(&layout), ["lab", "reports"]);
    assert_eq!(layout.folder_of("sales"), Some("reports"));
    assert_eq!(layout.folder_of("stock"), None);
}

#[test]
fn a_data_source_keeps_its_place_and_bookmarks_under_another_name() {
    let mut layout = arranged();
    let source = Bookmark {
        data_source: "sales".into(),
        object: None,
    };
    layout.toggle_bookmark(source.clone());
    layout.toggle_bookmark(table("sales"));
    layout.toggle_bookmark(table("stock"));
    layout.toggle_bookmark(source);
    assert_eq!(layout.bookmarks(), [table("sales"), table("stock")]);

    layout.rename_sources(&[("sales".into(), "shop".into())]);
    assert_eq!(layout.folder_of("sales"), None);
    assert_eq!(layout.folder_of("shop"), Some("team/reports"));
    assert_eq!(layout.bookmarks(), [table("shop"), table("stock")]);

    layout.rename_sources(&[
        ("shop".into(), "stock".into()),
        ("stock".into(), "shop".into()),
    ]);
    assert_eq!(layout.bookmarks(), [table("stock"), table("shop")]);
    assert_eq!(layout.folder_of("stock"), Some("team/reports"));
    layout.rename_sources(&[
        ("shop".into(), "stock".into()),
        ("stock".into(), "shop".into()),
    ]);

    layout.remove_source("shop");
    assert_eq!(layout.folder_of("shop"), None);
    assert_eq!(layout.bookmarks(), [table("stock")]);
}

#[test]
fn the_arrangement_survives_a_restart_and_the_other_parts_a_save_of_it() {
    let folder = Folder::new("explorer-layout");
    let store = folder.open();
    assert_eq!(
        store.load_explorer_layout("p").unwrap(),
        ExplorerLayout::default()
    );
    let hidden = ["audit".to_owned()].into();
    store.save_hidden_schemas("p", "sales", &hidden).unwrap();

    let mut layout = arranged();
    layout.rename_folder("team", "crew").unwrap();
    layout.toggle_bookmark(table("sales"));
    store.save_explorer_layout("p", &layout).unwrap();

    let store = folder.open();
    assert_eq!(store.load_explorer_layout("p").unwrap(), layout);
    assert_eq!(store.load_hidden_schemas("p", "sales").unwrap(), hidden);
}
