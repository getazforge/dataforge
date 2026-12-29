//! The context menu of the editor tabs, against the fake backend.

use std::time::UNIX_EPOCH;

use df_core::{ScriptRun, TxState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::backend::{Backend, Command, QueryCommand, RunReport, TxReport, TxRequest};
use crate::explorer::tests::dialog_open;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, click, open_in, write};

mod quit;
mod reopen;

type Commands = UnboundedReceiver<Command>;

// Where each entry sits in the menu; the separator takes a place too.
const CLOSE: usize = 0;
const CLOSE_OTHERS: usize = 1;
const CLOSE_ALL: usize = 2;
const CLOSE_RIGHT: usize = 3;
const REOPEN: usize = 5;

#[derive(Clone, Copy)]
enum Tab {
    Console(u64),
    Settings,
    DataSources,
}

impl Tab {
    fn close_button(self) -> ElementId {
        match self {
            Tab::Console(number) => ("close-console", number).into(),
            Tab::Settings => "close-settings".into(),
            Tab::DataSources => "close-data-sources".into(),
        }
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, None, cx);
    (workspace, commands, cx)
}

fn press(id: &'static str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.run_until_parked();
}

/// A point of the tab's name, just left of its close button.
fn name_of(tab: Tab, cx: &mut VisualTestContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    cx.run_until_parked();
    let button = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(tab.close_button()).bounds()
    });
    point(button.left() - px(12.), button.center().y)
}

fn select(tab: Tab, cx: &mut VisualTestContext) {
    let name = name_of(tab, cx);
    cx.simulate_click(name, Modifiers::default());
    cx.run_until_parked();
}

fn open_menu(tab: Tab, cx: &mut VisualTestContext) {
    let name = name_of(tab, cx);
    cx.simulate_mouse_down(name, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(name, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn choose(tab: Tab, entry: usize, cx: &mut VisualTestContext) {
    open_menu(tab, cx);
    cx.update(|window, cx| {
        window.within("popup-menu").click(entry, cx);
    });
    settle(cx);
}

/// Lets what was chosen or answered happen, over the frames it takes.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    }
}

fn answer_dialog(button: &'static str, cx: &mut VisualTestContext) {
    press(button, cx);
    settle(cx);
}

/// Which entries of the tab's menu can be chosen, then the menu is closed.
fn enabled(tab: Tab, cx: &mut VisualTestContext) -> [bool; 5] {
    open_menu(tab, cx);
    let enabled = cx.update(|window, _| {
        let menu = window.within("popup-menu");
        [CLOSE, CLOSE_OTHERS, CLOSE_ALL, CLOSE_RIGHT, REOPEN]
            .map(|entry| menu.find(entry).disabled() != Some(true))
    });
    cx.simulate_keystrokes("escape");
    settle(cx);
    enabled
}

/// The names of each group's tabs.
fn tabs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Vec<String>> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let groups = editors.groups(cx).into_iter();
        groups
            .map(|group| {
                let name = |id| match editors.number_of(id) {
                    Some(number) => editors.consoles[&number].panel.read(cx).name().to_string(),
                    None => {
                        let area = editors.dock_area.read(cx);
                        let panel = area.panel(id).expect("a docked panel");
                        panel.panel_name(cx).to_owned()
                    }
                };
                group.tabs.into_iter().map(name).collect()
            })
            .collect()
    })
}

fn consoles(numbers: &[u64]) -> Vec<Vec<String>> {
    vec![numbers.iter().map(|n| format!("Console {n}")).collect()]
}

/// What the consoles sent, skipping the explorer's.
fn sent(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<QueryCommand> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::Query(command) => Some(command),
            Command::Browse(_) => None,
        })
        .collect()
}

fn closed_sessions(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<u64> {
    sent(commands, cx)
        .into_iter()
        .filter_map(|command| match command {
            QueryCommand::Close(number) => Some(number),
            _ => None,
        })
        .collect()
}

/// Runs the active console and answers that its transaction stays open.
fn begin_transaction(commands: &mut Commands, cx: &mut VisualTestContext) {
    press("run", cx);
    let reply = sent(commands, cx)
        .into_iter()
        .find_map(|command| match command {
            QueryCommand::Run { reply, .. } => Some(reply),
            _ => None,
        })
        .expect("a run");
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: Vec::new(),
            not_run: 0,
            transaction: None,
        },
        tx_state: TxState::InTransaction,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

/// Three consoles, the second in a transaction.
fn three_with_a_transaction(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, mut commands, cx) = open(cx);
    press("new-console", cx);
    write(&workspace, "select 1;", cx);
    begin_transaction(&mut commands, cx);
    press("new-console", cx);
    (workspace, commands, cx)
}

#[gpui_kit::test]
fn close_closes_the_tab_it_was_opened_on(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    press("new-console", cx);
    press("new-console", cx);

    choose(Tab::Console(2), CLOSE, cx);

    assert_eq!(tabs(&workspace, cx), consoles(&[1, 3]));
    assert_eq!(closed_sessions(&mut commands, cx), [2]);
}

#[gpui_kit::test]
fn close_other_tabs_keeps_that_one(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("new-console", cx);
    press("open-settings", cx);
    press("new-console", cx);

    choose(Tab::Console(2), CLOSE_OTHERS, cx);

    assert_eq!(tabs(&workspace, cx), consoles(&[2]));
}

#[gpui_kit::test]
fn close_all_tabs_takes_every_kind_of_tab(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    press("open-settings", cx);
    press("open-data-sources", cx);
    press("new-console", cx);

    choose(Tab::Settings, CLOSE_ALL, cx);

    assert_eq!(tabs(&workspace, cx).concat(), [""; 0]);
    // A running query goes with its session, as with one tab.
    assert_eq!(closed_sessions(&mut commands, cx), [1, 2]);
}

#[gpui_kit::test]
fn close_tabs_to_the_right_leaves_those_before(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("new-console", cx);
    press("open-settings", cx);
    press("new-console", cx);

    choose(Tab::Console(2), CLOSE_RIGHT, cx);

    assert_eq!(tabs(&workspace, cx), consoles(&[1, 2]));
}

#[gpui_kit::test]
fn the_menu_acts_on_the_group_of_the_tab(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("new-console", cx);
    press("new-console", cx);
    press("split-right", cx);

    choose(Tab::Console(2), CLOSE_OTHERS, cx);

    let mut left = consoles(&[2]);
    left.extend(consoles(&[3]));
    assert_eq!(tabs(&workspace, cx), left);
}

#[gpui_kit::test]
fn entries_with_nothing_to_do_are_disabled(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    // Close, others, all, right, reopen.
    assert_eq!(
        enabled(Tab::Console(1), cx),
        [true, false, true, false, false]
    );

    press("new-console", cx);
    assert_eq!(
        enabled(Tab::Console(1), cx),
        [true, true, true, true, false]
    );
    assert_eq!(
        enabled(Tab::Console(2), cx),
        [true, true, true, false, false]
    );

    choose(Tab::Console(2), CLOSE, cx);
    assert_eq!(
        enabled(Tab::Console(1), cx),
        [true, false, true, false, true]
    );
}

#[gpui_kit::test]
fn cancel_stops_the_batch_at_the_open_transaction(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = three_with_a_transaction(cx);

    choose(Tab::Console(1), CLOSE_ALL, cx);
    assert!(dialog_open(cx));
    assert_eq!(tabs(&workspace, cx), consoles(&[2, 3]));
    answer_dialog("close-cancel", cx);

    assert!(!dialog_open(cx));
    assert_eq!(tabs(&workspace, cx), consoles(&[2, 3]));
    assert_eq!(closed_sessions(&mut commands, cx), [1]);

    // The batch is over: closing that console later closes nothing else.
    select(Tab::Console(2), cx);
    choose(Tab::Console(2), CLOSE, cx);
    answer_dialog("close-rollback", cx);
    reply_to_close(
        TxRequest::Close(df_core::CloseAnswer::Rollback),
        &mut commands,
        cx,
    );
    assert_eq!(tabs(&workspace, cx), consoles(&[3]));
}

#[gpui_kit::test]
fn escape_stops_the_batch_too(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = three_with_a_transaction(cx);

    choose(Tab::Console(3), CLOSE_OTHERS, cx);
    cx.simulate_keystrokes("escape");
    settle(cx);

    assert!(!dialog_open(cx));
    assert_eq!(tabs(&workspace, cx), consoles(&[2, 3]));
    assert_eq!(closed_sessions(&mut commands, cx), [1]);
}

fn reply_to_close(expected: TxRequest, commands: &mut Commands, cx: &mut VisualTestContext) {
    let (request, reply) = sent(commands, cx)
        .into_iter()
        .find_map(|command| match command {
            QueryCommand::Transaction { request, reply, .. } => Some((request, reply)),
            _ => None,
        })
        .expect("a transaction request");
    assert_eq!(request, expected);
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    reply.send(Ok(report)).expect("the console still waits");
    settle(cx);
}

#[gpui_kit::test]
fn an_answered_transaction_lets_the_batch_go_on(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = three_with_a_transaction(cx);

    choose(Tab::Console(1), CLOSE_ALL, cx);
    // The dialog loses the keyboard with the window, and has not gone.
    cx.deactivate_window();
    settle(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    answer_dialog("close-commit", cx);
    assert_eq!(tabs(&workspace, cx), consoles(&[2, 3]));
    reply_to_close(
        TxRequest::Close(df_core::CloseAnswer::Commit),
        &mut commands,
        cx,
    );

    assert!(!dialog_open(cx));
    assert_eq!(tabs(&workspace, cx).concat(), [""; 0]);
}

#[gpui_kit::test]
fn unsaved_data_sources_are_asked_about_in_a_batch(cx: &mut TestAppContext) {
    let folder = Folder::new("tab-menu-sources");
    let (backend, _commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);
    press("open-data-sources", cx);
    press("source-add", cx);
    cx.update(|window, cx| window.input("postg", cx));
    cx.simulate_keystrokes("enter");
    press("new-console", cx);
    let all = tabs(&workspace, cx);

    choose(Tab::DataSources, CLOSE_ALL, cx);
    assert!(dialog_open(cx));
    answer_dialog("close-sources-cancel", cx);
    // The first tab is the console that was there before the data sources.
    assert_eq!(tabs(&workspace, cx)[0], all[0][1..]);

    choose(Tab::DataSources, CLOSE_ALL, cx);
    answer_dialog("close-sources-discard", cx);
    assert_eq!(tabs(&workspace, cx).concat(), [""; 0]);
}
