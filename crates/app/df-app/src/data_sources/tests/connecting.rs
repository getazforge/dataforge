use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use df_core::connection::SecretKind;
use forge_secrets::MemoryStore;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::ssh::choose_auth;
use super::{add, click, fill, label, open, open_on, panel, save, shows};
use crate::data_sources::DataSourcesPanel;
use crate::data_sources::choices::Section;
use crate::data_sources::connection_test::Tested;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

/// Waits for the test, which runs on a thread the test executor knows nothing of.
pub(super) fn outcome(panel: &Entity<DataSourcesPanel>, cx: &mut VisualTestContext) -> String {
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        let running = panel.read_with(cx, |panel, _| panel.is_testing());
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
            panel.start_test(Tested::Connection, window, cx);
            assert!(panel.is_testing());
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
fn the_tunnel_is_tested_alone_and_says_what_failed(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("connecting-tunnel");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssh.id(), cx);
    click("source-test-tunnel", cx);
    assert!(!panel.read_with(cx, |panel, _| panel.is_testing()), "off");

    // Nothing listens at a port just given back.
    let free = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = free.local_addr().expect("it has one").port();
    drop(free);
    click("source-use-ssh", cx);
    fill(Field::SshHost, "127.0.0.1", cx);
    fill(Field::SshPort, &port.to_string(), cx);
    choose_auth(&panel, "Password", cx);
    fill(Field::SshPassword, "swordfish", cx);
    click("source-test-tunnel", cx);

    let failed = outcome(&panel, cx);
    let expected = format!("cannot connect to the SSH server 127.0.0.1:{port}: ");
    assert!(failed.starts_with(&expected), "{failed}");
}

#[gpui_kit::test]
#[ignore = "needs the dfaudit-sshd and dfaudit-pg-a containers"]
fn a_bastion_once_trusted_has_its_tunnel_tested_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("connecting-bastion");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    fill(Field::Host, "pg-a", cx);
    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    fill(Field::SshHost, "127.0.0.1", cx);
    fill(Field::SshPort, "52222", cx);
    fill(Field::SshUser, "tunnel", cx);
    choose_auth(&panel, "Password", cx);
    fill(Field::SshPassword, "Audit_pass1!", cx);

    click("source-test-tunnel", cx);
    outcome(&panel, cx);
    click("source-trust-host", cx);

    let reached = outcome(&panel, cx);
    assert!(reached.starts_with("Tunnel open "), "{reached}");
}

#[gpui_kit::test]
fn a_running_test_can_be_stopped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("connecting-stop");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    // Takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = silent.local_addr().expect("it has one").port();
    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    fill(Field::SshHost, "127.0.0.1", cx);
    fill(Field::SshPort, &port.to_string(), cx);
    choose_auth(&panel, "Password", cx);
    fill(Field::SshPassword, "swordfish", cx);
    assert!(!shows("source-stop-test", cx));
    click("source-test-tunnel", cx);
    let (mut client, _) = silent.accept().expect("the test connects");

    click("source-stop-test", cx);

    assert!(!panel.read_with(cx, |panel, _| panel.is_testing()));
    assert!(!shows("source-stop-test", cx));
    assert_eq!(label("source-test-result", cx), None);
    // The test hangs up, which ends what it had to say.
    let timeout = Some(Duration::from_secs(5));
    client.set_read_timeout(timeout).expect("it has a timeout");
    client
        .read_to_end(&mut Vec::new())
        .expect("the connection closes");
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
