//! What a run is asked about before it is sent.

use df_core::connection::{Environment, SourceLabel};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::ConsoleCommand;
use super::tests::sent;
use crate::backend::{Backend, Command, QueryCommand};
use crate::data_sources::tests::{click, label, shows, type_text};
use crate::workspace::event_tests::{PRODUCTION, label_source};
use crate::workspace::tests::{open_with, write};

type Commands = tokio::sync::mpsc::UnboundedReceiver<Command>;

fn sent_sql(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<String> {
    match sent(commands, cx)? {
        QueryCommand::Run { sql, .. } => Some(sql),
        _ => panic!("expected a run"),
    }
}

fn effects(cx: &mut VisualTestContext) -> Option<String> {
    label("production-effects", cx)
}

#[gpui_kit::test]
fn an_unguarded_delete_is_asked_about_on_any_source(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    let development = SourceLabel {
        environment: Some(Environment::Development),
        ..SourceLabel::default()
    };
    label_source(development, cx);

    write(&workspace, "delete from person where id = 1", cx);
    click("run", cx);
    assert!(sent_sql(&mut commands, cx).is_some(), "it has its where");

    write(&workspace, "delete from person", cx);
    click("run", cx);
    assert_eq!(sent_sql(&mut commands, cx), None);
    assert_eq!(effects(cx).as_deref(), Some("Delete every row of person"));
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("delete from person")
    );
    click("production-cancel", cx);
    assert_eq!(sent_sql(&mut commands, cx), None);

    click("run", cx);
    click("production-run", cx);
    assert_eq!(
        sent_sql(&mut commands, cx).as_deref(),
        Some("delete from person")
    );
}

#[gpui_kit::test]
fn a_script_and_a_selection_are_asked_about_too(cx: &mut TestAppContext) {
    const SCRIPT: &str = "select 1;\nupdate person set a = 1;\ntruncate person";
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, SCRIPT, cx);
    let console = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console is open").clone()
    });

    cx.update(|window, cx| {
        console.update(cx, |console, cx| {
            console.run_command(ConsoleCommand::RunScript, window, cx)
        });
    });
    assert_eq!(sent_sql(&mut commands, cx), None);
    assert_eq!(
        effects(cx).as_deref(),
        Some("Update every row of person\nDelete every row of person")
    );
    // Only what is dangerous is shown, and all of it runs after one answer.
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("update person set a = 1;\ntruncate person")
    );
    click("production-run", cx);
    assert!(!shows("production-run", cx));
    assert_eq!(sent_sql(&mut commands, cx).as_deref(), Some(SCRIPT));

    let start = SCRIPT.find("update").expect("it is there");
    cx.update(|_, cx| {
        let editor = console.read(cx).editor().clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(start..start + 23, cx)
        });
    });
    click("run", cx);
    assert_eq!(sent_sql(&mut commands, cx), None);
    assert_eq!(effects(cx).as_deref(), Some("Update every row of person"));
}

#[gpui_kit::test]
fn production_asks_once_and_wants_a_dropped_name_typed(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    label_source(PRODUCTION, cx);

    write(&workspace, "delete from person", cx);
    click("run", cx);
    assert_eq!(effects(cx).as_deref(), Some("Delete every row of person"));
    click("production-run", cx);
    assert!(!shows("production-run", cx), "one run asks one question");
    assert!(sent_sql(&mut commands, cx).is_some());

    write(&workspace, "drop table shop.\"Person\"", cx);
    click("run", cx);
    assert_eq!(effects(cx).as_deref(), Some("Drop table shop.Person"));
    type_text("person", cx);
    click("production-run", cx);
    assert_eq!(sent_sql(&mut commands, cx), None, "that is another name");
    cx.simulate_keystrokes("secondary-a");
    type_text("Person", cx);
    click("production-run", cx);
    assert!(sent_sql(&mut commands, cx).is_some());
}

#[gpui_kit::test]
fn a_drop_off_production_is_confirmed_without_typing_the_name(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);

    for (sql, effect) in [
        ("drop table person", "Drop table person"),
        ("drop view v", "Drop view v"),
    ] {
        write(&workspace, sql, cx);
        click("run", cx);
        assert_eq!(sent_sql(&mut commands, cx), None);
        assert_eq!(effects(cx).as_deref(), Some(effect));
        click("production-run", cx);
        assert_eq!(sent_sql(&mut commands, cx).as_deref(), Some(sql));
    }
}
