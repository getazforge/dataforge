use std::cell::RefCell;
use std::rc::Rc;

use df_core::connection::PasswordStorage;
use df_driver_api::{Engine, ServerCertificate};
use gpui_kit::component::WindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::ask;
use crate::backend::tests::profile;
use crate::data_sources::tests::{click, label};
use crate::workspace::tests::open;

pub(crate) fn certificate() -> ServerCertificate {
    ServerCertificate {
        reason: "the server's certificate is not trusted: unknown issuer".to_owned(),
        fingerprint: "AB:CD".to_owned(),
        subject: "CN=db\u{202e}gro".to_owned(),
        issuer: "CN=Shop CA".to_owned(),
        not_before: "2026-01-01 00:00:00 UTC".to_owned(),
        not_after: "2027-01-01 00:00:00 UTC".to_owned(),
        pem: "PEM".to_owned(),
    }
}

type Answers = Rc<RefCell<Vec<bool>>>;

/// Asks over an open window, and collects what is answered.
fn asked(cx: &mut TestAppContext) -> (Answers, &mut VisualTestContext) {
    let (_, cx) = open(cx);
    let answers = Answers::default();
    let given = answers.clone();
    let saved = profile("shop", Engine::Postgres, 5432, PasswordStorage::Never);
    cx.update(|window, cx| {
        let answer = move |trust, _: &mut _, _: &mut _| given.borrow_mut().push(trust);
        ask(&saved.profile.config, &certificate(), answer, window, cx);
    });
    (answers, cx)
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn it_shows_whose_certificate_it_is_and_why_it_was_refused(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    for (id, text) in [
        ("certificate-source", "shop"),
        ("certificate-host", "127.0.0.1:5432"),
        (
            "certificate-reason",
            "the server's certificate is not trusted: unknown issuer",
        ),
        ("certificate-fingerprint", "AB:CD"),
        // Nothing the server wrote hides or reorders the rest.
        ("certificate-subject", "CN=db\\u{202e}gro"),
        ("certificate-issuer", "CN=Shop CA"),
        ("certificate-from", "2026-01-01 00:00:00 UTC"),
        ("certificate-to", "2027-01-01 00:00:00 UTC"),
    ] {
        assert_eq!(label(id, cx).as_deref(), Some(text), "{id}");
    }
    assert!(answers.borrow().is_empty());
    click("certificate-trust", cx);
    assert_eq!(answers.take(), [true]);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn enter_escape_and_cancel_trust_nothing(cx: &mut TestAppContext) {
    for key in ["enter", "escape", ""] {
        let (answers, cx) = asked(cx);
        label("certificate-cancel", cx);
        if key.is_empty() {
            click("certificate-cancel", cx);
        } else {
            cx.simulate_keystrokes(key);
        }
        assert!(!is_open(cx), "{key}");
        assert_eq!(answers.take(), [false], "{key}");
    }
}

#[gpui_kit::test]
fn the_keyboard_reaches_trust(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    label("certificate-cancel", cx);
    cx.simulate_keystrokes("tab enter");
    assert!(!is_open(cx));
    assert_eq!(answers.take(), [true]);
}
