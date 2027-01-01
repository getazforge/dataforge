use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use df_core::connection::SecretKind;
use forge_secrets::MemoryStore;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{add, click, fill, label, open, open_on, panel};
use crate::data_sources::DataSourcesPanel;
use crate::data_sources::connection_test::Test;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

/// Waits for the test, which runs on a thread the test executor knows nothing of.
pub(super) fn outcome(panel: &Entity<DataSourcesPanel>, cx: &mut VisualTestContext) -> String {
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        let running = panel.read_with(cx, |panel, _| matches!(panel.test, Some(Test::Running(_))));
        if !running {
            return label("source-test-result", cx).expect("the test says how it went");
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn a_test_connects_with_what_is_typed_and_saves_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("connecting");
    fs::create_dir_all(&folder.0).expect("the folder is made");
    let file = folder.0.join("empty.sqlite");
    // An empty file is an empty database.
    fs::write(&file, "").expect("the file is written");
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    add("lite", cx);

    fill(Field::Database, &file.display().to_string(), cx);
    click("source-test", cx);
    let connected = outcome(&panel, cx);
    assert!(connected.starts_with("SQLite "), "{connected}");
    assert!(super::on_disk(&folder).is_empty());

    // What it said is not of the data source as it is now.
    let missing = folder.0.join("missing/shop.sqlite");
    fill(Field::Database, &missing.display().to_string(), cx);
    assert_eq!(label("source-test-result", cx), None);
    click("source-test", cx);
    let failed = outcome(&panel, cx);
    assert!(!failed.starts_with("SQLite "), "{failed}");
}

#[gpui_kit::test]
fn an_edit_or_another_source_drops_a_running_test(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("connecting-dropped");
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    add("lite", cx);
    click("source-apply", cx);
    add("lite", cx);
    let test = |cx: &mut VisualTestContext| {
        panel.update_in(cx, |panel, window, cx| {
            panel.start_test(window, cx);
            assert!(matches!(panel.test, Some(Test::Running(_))));
        });
    };

    test(cx);
    fill(Field::Database, "x", cx);
    assert!(panel.read_with(cx, |panel, _| panel.test.is_none()));
    click("source-apply", cx);
    test(cx);
    click(("data-source", 0_usize), cx);
    assert!(panel.read_with(cx, |panel, _| panel.test.is_none()));
}

#[gpui_kit::test]
fn a_test_has_the_typed_password_or_the_one_a_copy_takes(cx: &mut TestAppContext) {
    let folder = Folder::new("connecting-password");
    let (workspace, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    let panel = panel(&workspace, cx);
    let request = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, _| {
            let request = panel.request(panel.selected.expect("one is shown"));
            request.expect("it can be tested")
        })
    };
    let typed = |cx: &mut VisualTestContext| {
        let typed = request(cx).typed.remove(&SecretKind::Password);
        typed.map(|secret| secret.to_string())
    };
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);
    assert_eq!(typed(cx).as_deref(), Some("hunter2"));
    click("source-apply", cx);
    assert_eq!(typed(cx), None);

    let original = request(cx).saved.profile.password;
    assert!(original.is_some());
    click("source-duplicate", cx);
    let copy = request(cx);
    assert_eq!(copy.secrets_of.profile.password, original);
    assert_ne!(copy.saved.profile.password, original);
}
