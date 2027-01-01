//! Quitting the app, which closes every tab with the window.

use df_core::CloseAnswer;
use df_core::keymap::Action;
use df_core::workspace::WorkspaceStore;

use super::*;
use crate::editor_area::tests::{end_run, ending_sent};
use crate::main_menu::tests::open_menu as open_main_menu;
use crate::palette::tests::chord;
use crate::saved_tabs::DEFAULT_PROJECT;

fn window_open(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    !cx.cx.windows().is_empty()
}

fn quit(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(&chord(Action::Quit));
}

#[gpui_kit::test]
fn the_shortcut_saves_and_quits(cx: &mut TestAppContext) {
    let folder = Folder::new("quit-saves");
    let (backend, _commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);
    write(&workspace, "select 'kept'", cx);

    quit(cx);

    assert!(!window_open(cx));
    let tabs = WorkspaceStore::new(&folder.0)
        .load(DEFAULT_PROJECT)
        .unwrap();
    assert_eq!(tabs[0].text, "select 'kept'");
}

#[gpui_kit::test]
fn the_file_menu_quits(cx: &mut TestAppContext) {
    let (_workspace, _commands, cx) = open(cx);

    open_main_menu("File", cx);
    click("quit", cx);

    assert!(!window_open(cx));
}

#[gpui_kit::test]
fn the_start_window_quits_too(cx: &mut TestAppContext) {
    let folder = Folder::new("quit-start");
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    open_main_menu("File", cx);
    click("close_project", cx);
    cx.run_until_parked();

    let available = cx.update(|window, cx| {
        window.render_frame(cx);
        window.is_action_available(&crate::palette::Quit, cx)
    });

    assert!(available);
}

#[gpui_kit::test]
fn an_open_transaction_is_asked_about_before_quitting(cx: &mut TestAppContext) {
    let (_workspace, mut commands, cx) = three_with_a_transaction(cx);

    quit(cx);
    settle(cx);
    assert!(dialog_open(cx));
    answer_dialog("close-cancel", cx);
    assert!(!dialog_open(cx));
    assert!(window_open(cx));

    quit(cx);
    settle(cx);
    press("close-commit", cx);
    let (request, reply) = sent(&mut commands, cx)
        .into_iter()
        .find_map(|command| match command {
            QueryCommand::Transaction { request, reply, .. } => Some((request, reply)),
            _ => None,
        })
        .expect("a transaction request");
    assert_eq!(request, TxRequest::Close(CloseAnswer::Commit));
    assert!(window_open(cx));
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    reply.send(Ok(report)).expect("the console still waits");

    assert!(!window_open(cx));
}

#[gpui_kit::test]
fn a_statement_running_in_manual_mode_is_asked_about_before_quitting(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    write(&workspace, "select 1;", cx);
    choose_manual(&mut commands, cx);
    let run = start_run(&mut commands, cx);

    quit(cx);
    settle(cx);
    assert!(dialog_open(cx));
    answer_dialog("close-cancel", cx);
    assert!(window_open(cx));
    assert!(sent(&mut commands, cx).is_empty(), "the run goes on");

    quit(cx);
    settle(cx);
    press("close-rollback", cx);
    let (request, reply) = ending_sent(&mut commands, cx).expect("it is rolled back");
    assert_eq!(request, TxRequest::Close(CloseAnswer::Rollback));
    // The run ends first, as it was sent first.
    end_run(run, TxState::Idle, cx);
    assert!(window_open(cx));
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    reply.send(Ok(report)).expect("the console still waits");

    assert!(!window_open(cx));
}
