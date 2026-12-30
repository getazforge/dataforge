//! The URL of a data source, which says the same as its other fields.

use df_driver_api::Engine;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{add, click, fill, form, label, on_disk, open, panel, save, shows};
use crate::data_sources::form::Field;
use crate::workspace::Workspace;
use crate::workspace::tests::Folder;

fn url(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    panel(workspace, cx).read_with(cx, |panel, cx| panel.inputs.text(Field::Url, cx))
}

#[gpui_kit::test]
fn the_url_follows_the_fields_and_they_follow_it(cx: &mut TestAppContext) {
    let folder = Folder::new("url-follows");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    assert_eq!(url(&workspace, cx), "postgres://audit@db:5432/shop");

    fill(Field::Host, "other", cx);
    fill(Field::Port, "6000", cx);
    fill(Field::User, "", cx);
    fill(Field::Database, "sales", cx);
    assert_eq!(url(&workspace, cx), "postgres://other:6000/sales");

    fill(Field::Url, "mysql://ann@third/shop", cx);
    assert_eq!(
        form(&workspace, cx),
        ["a", "third", "3306", "shop", "ann", ""]
    );
    assert_eq!(url(&workspace, cx), "mysql://ann@third/shop", "as typed");
    click("source-apply", cx);
    let saved = on_disk(&folder).remove(0);
    assert_eq!(saved.engine, Engine::MySql);
    assert_eq!((saved.host.as_str(), saved.port), ("third", 3306));
}

#[gpui_kit::test]
fn a_url_that_cannot_be_read_is_marked_and_never_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("url-refused");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);

    fill(Field::Url, "postgres://ann:hunter2@db/shop", cx);
    assert_eq!(
        label("source-url-error", cx).as_deref(),
        Some("a password in the URL is not supported")
    );
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].user.as_deref(), Some("audit"));

    // Another field writes it again.
    fill(Field::Host, "other", cx);
    assert_eq!(label("source-url-error", cx), None);
    assert_eq!(url(&workspace, cx), "postgres://audit@other:5432/shop");
}

#[gpui_kit::test]
fn an_engine_without_urls_shows_none(cx: &mut TestAppContext) {
    let folder = Folder::new("url-none");
    let (_, cx) = open(&folder, cx);
    add("redis", cx);
    assert!(!shows(Field::Url.id(), cx));
}
