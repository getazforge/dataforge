use std::cell::Cell;
use std::rc::Rc;

use df_core::connection::certificate_fingerprint;
use df_driver_api::SslMode;
use df_test_tls::{Identity, Protocol, front};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::connecting::outcome;
use super::{click, dialog_open, fill, label, open, panel, save, shows, store};
use crate::data_sources::choices::Section;
use crate::data_sources::connection_test::{Test, Tested};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

const SHOWN: &str = "source-trusted-certificate";

/// `a` in `folder`, over TLS to `port` of this machine.
fn save_local(folder: &Folder, port: u16, trusted: Option<String>) {
    save(folder, &["a"]);
    let store = store(folder);
    let mut saved = store.load("a").expect("it loads");
    let config = &mut saved.profile.config;
    config.host = "127.0.0.1".to_owned();
    config.port = port;
    config.ssl_mode = SslMode::VerifyFull { root_cert: None };
    config.trusted_certificate = trusted;
    store.save(&saved, None).expect("it is written");
}

fn identity(name: &str) -> Identity {
    let name = format!("df-app-{}-{name}", std::process::id());
    Identity::new(&std::env::temp_dir(), &name, 2)
}

fn trusted(folder: &Folder) -> Option<String> {
    let saved = store(folder).load("a").expect("it loads");
    saved.profile.config.trusted_certificate
}

#[gpui_kit::test]
fn the_trusted_certificate_shows_until_removed_or_the_host_changes(cx: &mut TestAppContext) {
    let folder = Folder::new("trusted-shown");
    let pem = identity("shown").pem();
    save_local(&folder, 5432, Some(pem.clone()));
    let (_, cx) = open(&folder, cx);
    click(Section::Ssl.id(), cx);
    assert_eq!(label(SHOWN, cx), certificate_fingerprint(&pem));

    click("source-untrust", cx);
    assert!(!shows(SHOWN, cx));
    click("source-revert", cx);
    assert!(shows(SHOWN, cx));
    click(Section::General.id(), cx);
    fill(Field::Host, "db.example.test", cx);
    click(Section::Ssl.id(), cx);
    assert!(!shows(SHOWN, cx));
    assert_eq!(trusted(&folder), Some(pem));

    click("source-apply", cx);
    assert_eq!(trusted(&folder), None);
}

#[gpui_kit::test]
fn a_test_asks_to_trust_a_certificate_which_is_then_applied(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Folder::new("trusted-test");
    let identity = identity("test");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime");
    // Nothing is behind it, so a server that is trusted only closes the connection.
    let upstream = "127.0.0.1:1".to_owned();
    let (port, _) = runtime.block_on(front(&identity, Protocol::Postgres, upstream));
    save_local(&folder, port, None);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    let test = |cx: &mut VisualTestContext| {
        click("source-test", cx);
        outcome(&panel, cx)
    };

    let refused = test(cx);
    assert!(refused.contains("certificate"), "{refused}");
    let fingerprint = label("certificate-fingerprint", cx).expect("the dialog shows it");
    assert!(refused.contains(&fingerprint), "{refused}");
    click("certificate-cancel", cx);
    assert!(!dialog_open(cx));
    click(Section::Ssl.id(), cx);
    assert!(!shows(SHOWN, cx));

    test(cx);
    let (ran, seen) = (Rc::new(Cell::new(None)), panel.clone());
    let again = ran.clone();
    let _watching = cx.update(|_, cx| {
        cx.observe(&seen, move |panel, cx| {
            if let Some(Test::Running(tested, _)) = panel.read(cx).test {
                again.set(Some(tested));
            }
        })
    });
    click("certificate-trust", cx);
    assert_eq!(ran.get(), Some(Tested::Connection));
    let after = outcome(&panel, cx);
    assert!(!after.contains("certificate"), "{after}");
    assert!(!dialog_open(cx));
    assert_eq!(label(SHOWN, cx), Some(fingerprint));
    assert_eq!(trusted(&folder), None);
    click("source-apply", cx);
    assert_eq!(trusted(&folder), Some(identity.pem()));
}
