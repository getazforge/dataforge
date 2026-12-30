//! Another data source chosen while the one shown has unsaved changes.

use gpui_kit::TestAppContext;

use super::{
    add, click, dialog_open, fill, form, label, listed, names_on_disk, on_disk, open, save,
};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

const SECOND: (&str, usize) = ("data-source", 1);

#[gpui_kit::test]
fn choosing_another_asks_and_goes_on_as_answered(cx: &mut TestAppContext) {
    let folder = Folder::new("leaving-choose");
    save(&folder, &["a", "b"]);
    let (workspace, cx) = open(&folder, cx);
    fill(Field::Host, "other", cx);

    click(SECOND, cx);
    assert!(dialog_open(cx));
    click("close-sources-cancel", cx);
    assert_eq!(form(&workspace, cx)[..2], ["a", "other"]);

    click(SECOND, cx);
    click("close-sources-discard", cx);
    assert_eq!(form(&workspace, cx)[0], "b");
    fill(Field::Host, "second", cx);
    click(("data-source", 0_usize), cx);
    click("close-sources-apply", cx);

    assert_eq!(form(&workspace, cx)[..2], ["a", "db"]);
    let hosts: Vec<_> = on_disk(&folder).into_iter().map(|c| c.host).collect();
    assert_eq!(hosts, ["db", "second"]);
    // With nothing unsaved it just goes.
    click(SECOND, cx);
    assert!(!dialog_open(cx));
    assert_eq!(form(&workspace, cx)[0], "b");
}

#[gpui_kit::test]
fn a_refused_name_is_not_lost_without_asking(cx: &mut TestAppContext) {
    let folder = Folder::new("leaving-refused");
    save(&folder, &["a", "b"]);
    let (workspace, cx) = open(&folder, cx);
    fill(Field::Name, "b", cx);

    click("close-data-sources", cx);
    assert!(dialog_open(cx));
    click("close-sources-cancel", cx);
    click(SECOND, cx);
    // It cannot be written.
    click("close-sources-apply", cx);
    assert!(dialog_open(cx));
    click("close-sources-discard", cx);
    assert_eq!(form(&workspace, cx)[0], "b");
    assert_eq!(listed(cx), ["a", "b"]);
}

#[gpui_kit::test]
fn adding_and_duplicating_ask_too(cx: &mut TestAppContext) {
    let folder = Folder::new("leaving-add");
    let (workspace, cx) = open(&folder, cx);
    add("postg", cx);

    add("mysql", cx);
    click("close-sources-discard", cx);
    assert_eq!(listed(cx), ["MySQL"]);
    assert_eq!(label("source-engine", cx).as_deref(), Some("MySQL"));

    click("source-duplicate", cx);
    click("close-sources-apply", cx);
    assert_eq!(names_on_disk(&folder), ["MySQL"]);
    assert_eq!(form(&workspace, cx)[0], "MySQL [2]");

    // Nothing is left to copy.
    click("source-duplicate", cx);
    click("close-sources-discard", cx);
    assert_eq!(listed(cx), ["MySQL"]);
}
