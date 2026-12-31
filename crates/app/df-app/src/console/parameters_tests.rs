//! What a run with `:name` parameters asks for, and what it sends.

use df_core::ParamValues;
use df_driver_api::Engine;
use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::ConsoleCommand;
use super::tests::{Commands, console, open, sent};
use crate::backend::{Backend, QueryCommand};
use crate::data_sources::tests::{click, label, shows, type_text};
use crate::workspace::event_tests::{PRODUCTION, label_source};
use crate::workspace::tests::{open_with, write};

fn sent_run(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<(String, ParamValues)> {
    match sent(commands, cx)? {
        QueryCommand::Run { sql, values, .. } => Some((sql, values)),
        _ => panic!("expected a run"),
    }
}

fn values(pairs: &[(&str, Option<&str>)]) -> ParamValues {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.map(str::to_owned)))
        .collect()
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_runs_with_the_values_and_they_are_remembered(cx: &mut TestAppContext) {
    const SQL: &str = "select :b::int, ':no', :a from t where x = :b /* :c */ and 1 = 1";
    let (workspace, mut commands, cx) = open(cx);
    write(&workspace, SQL, cx);

    click("run", cx);
    assert_eq!(sent_run(&mut commands, cx), None);
    type_text("1", cx);
    keys("tab tab", cx);
    type_text("x' or 1", cx);
    keys("enter", cx);
    let given = values(&[("b", Some("1")), ("a", Some("x' or 1"))]);
    assert_eq!(
        sent_run(&mut commands, cx),
        Some((SQL.to_owned(), given.clone()))
    );
    assert!(!shows("parameters-run", cx));

    click("run", cx);
    click("parameters-run", cx);
    assert_eq!(sent_run(&mut commands, cx), Some((SQL.to_owned(), given)));
}

#[gpui_kit::test]
fn a_value_is_made_null_from_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    write(&workspace, "select :a", cx);

    click("run", cx);
    keys("tab", cx);
    // A box is ticked when the key comes up.
    let keystroke = Keystroke::parse("space").expect("it is a key");
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
    keys("enter", cx);
    let sent = sent_run(&mut commands, cx).map(|(_, values)| values);
    assert_eq!(sent, Some(values(&[("a", None)])));

    click("run", cx);
    click(("parameter-null", 0usize), cx);
    click("parameters-run", cx);
    let sent = sent_run(&mut commands, cx).map(|(_, values)| values);
    assert_eq!(sent, Some(values(&[("a", Some(""))])));
}

#[gpui_kit::test]
fn escape_and_cancel_run_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    write(&workspace, "select :a", cx);

    click("run", cx);
    keys("escape", cx);
    assert!(!shows("parameters-run", cx));
    assert_eq!(sent_run(&mut commands, cx), None);

    click("run", cx);
    click("parameters-cancel", cx);
    assert!(!shows("parameters-run", cx));
    assert_eq!(sent_run(&mut commands, cx), None);
}

#[gpui_kit::test]
fn a_script_asks_once_and_production_still_confirms(cx: &mut TestAppContext) {
    const SCRIPT: &str = "select :a;\nupdate t set x = :a where y = :b";
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    label_source(PRODUCTION, cx);
    write(&workspace, SCRIPT, cx);
    let console = console(&workspace, cx);

    cx.update(|window, cx| {
        console.update(cx, |console, cx| {
            console.run_command(ConsoleCommand::RunScript, window, cx)
        });
    });
    type_text("1", cx);
    keys("tab tab", cx);
    type_text("2", cx);
    keys("enter", cx);
    assert!(!shows("parameters-run", cx));
    assert_eq!(sent_run(&mut commands, cx), None);
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some(SCRIPT),
        "the confirmation shows the names, not the values"
    );
    click("production-run", cx);
    let given = values(&[("a", Some("1")), ("b", Some("2"))]);
    assert_eq!(
        sent_run(&mut commands, cx),
        Some((SCRIPT.to_owned(), given))
    );
}

#[gpui_kit::test]
fn an_engine_that_cannot_bind_says_so(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::Redis);
    let (workspace, cx) = open_with(backend, cx);

    write(&workspace, "GET :id", cx);
    click("run", cx);
    assert!(!shows("parameters-run", cx));
    assert_eq!(sent_run(&mut commands, cx), None);

    write(&workspace, "GET user:id", cx);
    click("run", cx);
    assert!(sent_run(&mut commands, cx).is_some());
}
