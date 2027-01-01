use std::cell::RefCell;
use std::rc::Rc;

use df_core::connection::SecretKind;
use forge_secrets::Secret;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::ask;
use crate::data_sources::tests::{click, label, type_text};
use crate::workspace::tests::open;

type Answers = Rc<RefCell<Vec<Option<String>>>>;

/// Asks over an open window, and collects what is answered.
fn asked(cx: &mut TestAppContext) -> (Answers, &mut VisualTestContext) {
    let (_, cx) = open(cx);
    let answers = Answers::default();
    let given = answers.clone();
    cx.update(|window, cx| {
        let answer = move |secret: Option<Secret>, _: &mut _, _: &mut _| {
            given
                .borrow_mut()
                .push(secret.map(|secret| secret.to_string()));
        };
        let kind = SecretKind::Password;
        ask(kind, "shop".into(), "Save", answer, window, cx);
    });
    assert!(is_open(cx));
    (answers, cx)
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.has_active_dialog(cx)
    })
}

fn press(key: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_button_gives_what_was_typed(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    assert_eq!(label("password-submit", cx).as_deref(), Some("Save"));
    type_text("hunter2", cx);
    click("password-submit", cx);
    assert_eq!(answers.take(), [Some("hunter2".to_owned())]);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn enter_gives_what_was_typed_once(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    type_text("hunter2", cx);
    press("enter", cx);
    press("enter", cx);
    assert_eq!(answers.take(), [Some("hunter2".to_owned())]);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn cancel_gives_nothing(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    type_text("hunter2", cx);
    click("password-cancel", cx);
    assert_eq!(answers.take(), [None]);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn escape_gives_nothing(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    press("escape", cx);
    press("escape", cx);
    assert_eq!(answers.take(), [None]);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn an_empty_password_is_not_given(cx: &mut TestAppContext) {
    let (answers, cx) = asked(cx);
    click("password-submit", cx);
    press("enter", cx);
    assert!(answers.borrow().is_empty());
    assert!(is_open(cx));
}
