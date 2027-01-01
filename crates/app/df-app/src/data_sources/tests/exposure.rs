//! The mark of a connection that is not protected, in the form and in the explorer.

use std::path::PathBuf;

use df_driver_api::{Engine, SslMode};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{
    add, click, dialog_open, fill, label, main_window, on_disk, open, panel, save, shows, store,
};
use crate::data_sources::choices::Section;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

const NOT_ENCRYPTED: Option<&str> = Some("Not encrypted");

fn in_form(cx: &mut VisualTestContext) -> Option<String> {
    label("source-ssl-exposure", cx)
}

fn in_explorer(cx: &mut VisualTestContext) -> Option<String> {
    label("source-exposure", main_window(cx))
}

#[gpui_kit::test]
fn the_mark_follows_the_mode_in_the_form_and_once_applied_in_the_explorer(cx: &mut TestAppContext) {
    let folder = Folder::new("exposure-mode");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    // What is saved is listed in the explorer with the first change that is applied.
    click(Section::Options.id(), cx);
    click("source-read-only", cx);
    click("source-apply", cx);
    click(Section::Ssl.id(), cx);
    assert_eq!(in_form(cx).as_deref(), NOT_ENCRYPTED);
    assert_eq!(in_explorer(cx).as_deref(), NOT_ENCRYPTED);

    for (mode, shown) in [
        ("Require", Some("Certificate not checked")),
        ("Verify CA and host", None),
    ] {
        panel.update(cx, |panel, cx| panel.choose_ssl_mode(mode, cx));
        assert_eq!(in_form(cx).as_deref(), shown, "{mode}");
        click("source-apply", cx);
        assert!(!dialog_open(cx), "{mode}");
        assert_eq!(in_explorer(cx), None, "{mode}");
    }
}

#[gpui_kit::test]
fn an_engine_without_tls_is_marked_in_the_explorer_when_remote(cx: &mut TestAppContext) {
    let folder = Folder::new("exposure-engine");
    let (_, cx) = open(&folder, cx);
    add("mysql", cx);
    click("source-apply", cx);
    let saved = &store(&folder).load_all().expect("it loads")[0];
    assert_eq!(saved.profile.config.engine, Engine::MySql);
    assert_eq!(in_explorer(cx), None, "on this machine");

    fill(Field::Host, "db.example.test", cx);
    click("source-apply", cx);
    assert_eq!(in_explorer(cx).as_deref(), NOT_ENCRYPTED);
}

#[gpui_kit::test]
fn a_remote_redis_is_verified_and_takes_a_ca_file(cx: &mut TestAppContext) {
    verified_and_takes_a_ca_file("redis", cx);
}

#[gpui_kit::test]
fn a_remote_sql_server_is_verified_and_takes_a_ca_file(cx: &mut TestAppContext) {
    verified_and_takes_a_ca_file("sql server", cx);
}

fn verified_and_takes_a_ca_file(driver: &'static str, cx: &mut TestAppContext) {
    let folder = Folder::new(&format!("exposure-{driver}"));
    let (_, cx) = open(&folder, cx);
    add(driver, cx);
    fill(Field::Host, "db.example.test", cx);
    click("source-apply", cx);
    let verified = SslMode::VerifyFull { root_cert: None };
    assert_eq!(on_disk(&folder)[0].ssl_mode, verified);
    assert_eq!(in_explorer(cx), None);

    click(Section::Ssl.id(), cx);
    assert!(shows(Field::RootCert.id(), cx));
}

/// Apart from the two above: a new MongoDB source is not verified until the mode is picked.
#[gpui_kit::test]
fn a_verified_mongodb_keeps_its_ca_file(cx: &mut TestAppContext) {
    let folder = Folder::new("exposure-mongodb");
    let (workspace, cx) = open(&folder, cx);
    add("mongo", cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssl.id(), cx);
    panel.update(cx, |panel, cx| {
        panel.choose_ssl_mode("Verify CA and host", cx);
    });
    assert!(shows(Field::RootCert.id(), cx));

    fill(Field::RootCert, "/ca.pem", cx);
    click("source-apply", cx);
    let root_cert = Some(PathBuf::from("/ca.pem"));
    assert_eq!(
        on_disk(&folder)[0].ssl_mode,
        SslMode::VerifyFull { root_cert }
    );
}
