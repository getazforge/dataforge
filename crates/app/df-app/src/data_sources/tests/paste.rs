use std::sync::Arc;

use df_driver_api::{Engine, SslMode};
use forge_secrets::{MemoryStore, SecretStore};
use gpui_kit::{ClipboardItem, TestAppContext, VisualTestContext};

use super::{add, click, fill, form, label, on_disk, open_on, store, type_text};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

fn paste_in_host(text: &str, cx: &mut VisualTestContext) {
    click(Field::Host.id(), cx);
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    cx.simulate_keystrokes("secondary-a secondary-v");
    cx.run_until_parked();
}

/// Every file below the configuration folder, joined.
fn everything_written(folder: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(folder).expect("the folder lists") {
        let path = entry.expect("the folder lists").path();
        if path.is_dir() {
            text += &everything_written(&path);
        } else {
            text += &String::from_utf8_lossy(&std::fs::read(path).expect("the file reads"));
        }
    }
    text
}

#[gpui_kit::test]
fn a_uri_pasted_in_host_fills_the_form_and_hides_its_password(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-paste");
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    add("mysql", cx);

    paste_in_host(
        "postgres://ann:hunt%26er2@[::1]:6000/shop?sslmode=require",
        cx,
    );

    assert_eq!(
        form(&workspace, cx),
        ["MySQL", "::1", "6000", "shop", "ann", "hunt&er2"]
    );
    assert_eq!(label("source-engine", cx).as_deref(), Some("PostgreSQL"));
    click("source-apply", cx);

    let [saved] = on_disk(&folder).try_into().expect("one profile");
    assert_eq!(saved.engine, Engine::Postgres);
    assert_eq!((saved.host.as_str(), saved.port), ("::1", 6000));
    assert_eq!(saved.ssl_mode, SslMode::Require);
    let saved = store(&folder).load("MySQL").expect("it loads");
    let reference = saved.profile.password.expect("it has a password");
    let kept = secrets.get(&reference).expect("the store answers");
    assert_eq!(kept.expect("it is kept").as_str(), "hunt&er2");
    let written = everything_written(&folder.0);
    assert!(!written.contains("hunt"), "{written}");
}

#[gpui_kit::test]
fn a_pasted_uri_without_a_mode_gets_the_default_of_its_host(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-paste-mode");
    let (_, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    let verified = SslMode::VerifyFull { root_cert: None };
    for (url, then, mode) in [
        ("postgres://db/shop", "other", verified),
        ("postgres://db/shop", "localhost", SslMode::Disable),
        // Off, as asked: the host typed later does not turn it on.
        (
            "postgres://db/shop?sslmode=disable",
            "other",
            SslMode::Disable,
        ),
    ] {
        add("postg", cx);
        paste_in_host(url, cx);
        fill(Field::Host, then, cx);
        fill(Field::Name, "Pasted", cx);
        click("source-apply", cx);
        let saved = store(&folder).load("Pasted").expect("it loads");
        assert_eq!(saved.profile.config.ssl_mode, mode, "{url}, then {then}");
        fill(Field::Name, &format!("{then} {mode}"), cx);
        click("source-apply", cx);
    }
}

#[gpui_kit::test]
fn a_uri_that_cannot_be_read_changes_nothing_and_shows_no_password(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-paste-bad");
    let (workspace, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    add("postg", cx);

    paste_in_host("postgres://ann:hunter2@db:port/shop", cx);

    let error = label("source-error", cx).expect("it says why");
    assert_eq!(error, "the port in the URL is not a number from 1 to 65535");
    assert_eq!(form(&workspace, cx)[1], "localhost");
    // A host name is pasted as any text.
    paste_in_host("db.example.test", cx);
    assert_eq!(form(&workspace, cx)[1], "db.example.test");
    assert_eq!(label("source-error", cx), None);
}

#[gpui_kit::test]
fn a_uri_typed_in_host_is_never_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-typed-uri");
    let (_, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    add("postg", cx);

    fill(Field::Host, "postgres://ann:hunter2@db", cx);
    assert_eq!(
        label("source-host-error", cx).as_deref(),
        Some("Not a host name")
    );
    click("source-apply", cx);
    assert!(on_disk(&folder).is_empty());

    fill(Field::Host, "db", cx);
    type_text("1", cx);
    assert_eq!(label("source-host-error", cx), None);
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].host, "db1");
}

#[gpui_kit::test]
fn a_sqlite_uri_fills_the_file(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-paste-sqlite");
    let (workspace, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    add("postg", cx);

    paste_in_host("sqlite:///data/shop.db", cx);

    assert_eq!(form(&workspace, cx)[3], "/data/shop.db");
    assert_eq!(label("source-engine", cx).as_deref(), Some("SQLite"));
}
