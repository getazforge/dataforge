use std::time::UNIX_EPOCH;

use df_core::{CoreError, ScriptRun, TxState};
use gpui_kit::component::dock::{DockPlacement, PaneNode, PaneRef, PanelId};
use gpui_kit::component::input::Position;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Axis, Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use crate::backend::{Command, QueryCommand, RunReport, TxReport, TxRequest};
use crate::palette::tests::keys;
use crate::workspace::Workspace;
use crate::workspace::tests::{click, open, shown};

/// The editor area as it is split: the numbers of each group's consoles, and the
/// one on screen.
#[derive(Debug, PartialEq)]
pub(super) enum Shape {
    Tabs(Vec<u64>, u64),
    Split(Axis, Vec<Shape>),
    Empty,
}

pub(super) use Shape::{Empty, Split, Tabs};

pub(super) fn shape(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Shape {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let area = workspace.dock_area().read(cx);
        let editors = workspace.editors().read(cx);
        let tree = area
            .layout(DockPlacement::Center)
            .expect("the area has a centre");
        node_shape(tree.root(), &|id| {
            editors.number_of(id).expect("a console tab")
        })
    })
}

fn node_shape(node: &PaneNode, number: &dyn Fn(PanelId) -> u64) -> Shape {
    match node.kind() {
        PaneRef::Tabs { panels, active_ix } => Tabs(
            panels.iter().map(|id| number(*id)).collect(),
            number(panels[active_ix]),
        ),
        PaneRef::Split { axis, children, .. } => {
            let mut children: Vec<_> = children
                .iter()
                .map(|child| node_shape(child, number))
                .collect();
            match children.len() {
                0 => Empty,
                // The centre is always a split, even around a single group.
                1 => children.remove(0),
                _ => Split(axis, children),
            }
        }
    }
}

pub(super) fn active(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(String, String)> {
    cx.run_until_parked();
    let status_line = workspace.read_with(cx, |workspace, _| workspace.status_line().clone());
    status_line.read_with(cx, |line, cx| {
        Some((line.console(cx)?.to_string(), line.caret(cx)?))
    })
}

pub(super) fn close(number: u64, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", number), cx);
    });
    cx.run_until_parked();
}

/// The query command that `wanted` takes, of those sent since the last call.
pub(super) fn query_sent<T>(
    commands: &mut UnboundedReceiver<Command>,
    cx: &mut VisualTestContext,
    wanted: impl FnMut(QueryCommand) -> Option<T>,
) -> Option<T> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::Query(command) => Some(command),
            _ => None,
        })
        .find_map(wanted)
}

/// Puts the active console in manual mode.
pub(super) fn choose_manual(commands: &mut UnboundedReceiver<Command>, cx: &mut VisualTestContext) {
    click("tx-mode", cx);
    cx.run_until_parked();
    click("tx-manual", cx);
    let reply = query_sent(commands, cx, |command| match command {
        QueryCommand::Transaction { reply, .. } => Some(reply),
        _ => None,
    });
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    let sent = reply.expect("the mode is asked for").send(Ok(report));
    sent.expect("the console waits");
    cx.run_until_parked();
}

/// What the answer to a run is sent to.
pub(super) type RunReply = oneshot::Sender<Result<RunReport, CoreError>>;

/// Runs the active console and leaves its statement running.
pub(super) fn start_run(
    commands: &mut UnboundedReceiver<Command>,
    cx: &mut VisualTestContext,
) -> RunReply {
    click("run", cx);
    let reply = query_sent(commands, cx, |command| match command {
        QueryCommand::Run { reply, .. } => Some(reply),
        _ => None,
    });
    reply.expect("it runs")
}

/// Ends the run, leaving the transaction in `state`.
pub(super) fn end_run(reply: RunReply, state: TxState, cx: &mut VisualTestContext) {
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: Vec::new(),
            not_run: 0,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: state,
    };
    reply.send(Ok(report)).expect("the console waits");
    cx.run_until_parked();
}

/// The request to end a transaction sent since the last call, and what answers it.
pub(super) fn ending_sent(
    commands: &mut UnboundedReceiver<Command>,
    cx: &mut VisualTestContext,
) -> Option<(TxRequest, oneshot::Sender<Result<TxReport, CoreError>>)> {
    query_sent(commands, cx, |command| match command {
        QueryCommand::Transaction { request, reply, .. } => Some((request, reply)),
        _ => None,
    })
}

pub(super) fn press(id: &'static str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.run_until_parked();
}

fn move_caret(workspace: &Entity<Workspace>, line: u32, cx: &mut VisualTestContext) {
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console
            .expect("a console is open")
            .read(cx)
            .editor()
            .clone()
    });
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line, 0), window, cx);
        });
    });
}

pub(super) fn status(console: &str, caret: &str) -> Option<(String, String)> {
    Some((console.to_owned(), caret.to_owned()))
}

#[gpui_kit::test]
fn a_new_console_is_a_tab_and_closing_removes_it(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![1], 1));

    press("new-console", cx);
    press("new-console", cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![1, 2, 3], 3));
    assert_eq!(active(&workspace, cx), status("Console 3", "1:1"));

    close(3, cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![1, 2], 2));
    close(1, cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![2], 2));
    assert_eq!(active(&workspace, cx), status("Console 2", "1:1"));
}

#[gpui_kit::test]
fn closing_the_last_console_leaves_an_area_that_fills_again(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);

    close(1, cx);
    assert_eq!(shape(&workspace, cx), Empty);
    assert_eq!(active(&workspace, cx), None);
    assert_eq!(shown(cx), [true, false, true]);

    press("new-console", cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![2], 2));
    assert_eq!(shown(cx), [true, true, true]);
}

#[gpui_kit::test]
fn split_right_and_split_down_make_two_groups(cx: &mut TestAppContext) {
    for (button, axis) in [
        ("split-right", Axis::Horizontal),
        ("split-down", Axis::Vertical),
    ] {
        let (workspace, cx) = open(cx);
        press("new-console", cx);
        press(button, cx);
        let split = || Split(axis, vec![Tabs(vec![1, 2], 2), Tabs(vec![2], 2)]);
        assert_eq!(shape(&workspace, cx), split());
        // There is no third pane.
        press(button, cx);
        assert_eq!(shape(&workspace, cx), split());
        assert_eq!(active(&workspace, cx), status("Console 2", "1:1"));
    }
}

/// Leaves the active console alone in a pane at the right.
fn split_off(number: u64, cx: &mut VisualTestContext) {
    press("split-right", cx);
    close(number, cx);
}

#[gpui_kit::test]
fn a_new_console_joins_the_active_group(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    press("new-console", cx);
    press("new-console", cx);
    split_off(3, cx);
    // The first group shows a tab that is not its last, and keeps showing it.
    click_tab(1, cx);
    click_tab(3, cx);
    press("new-console", cx);

    assert_eq!(
        shape(&workspace, cx),
        Split(
            Axis::Horizontal,
            vec![Tabs(vec![1, 2], 1), Tabs(vec![3, 4], 4)]
        )
    );
}

#[gpui_kit::test]
fn closing_the_last_tab_of_a_group_removes_the_split(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    press("new-console", cx);
    split_off(2, cx);

    close(2, cx);

    assert_eq!(shape(&workspace, cx), Tabs(vec![1], 1));
    assert_eq!(active(&workspace, cx), status("Console 1", "1:1"));
}

/// Clicks a console's tab on its name, just left of the close button.
pub(super) fn click_tab(number: u64, cx: &mut VisualTestContext) {
    let close_button = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("close-console", number)).bounds()
    });
    let name = point(close_button.left() - px(12.), close_button.center().y);
    cx.simulate_click(name, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_status_bar_follows_the_console_with_focus(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    move_caret(&workspace, 1, cx);
    press("new-console", cx);
    press("new-console", cx);
    split_off(3, cx);
    assert_eq!(active(&workspace, cx), status("Console 3", "1:1"));

    // Another group's hidden tab: it is shown, and takes the status bar with it.
    click_tab(1, cx);
    assert_eq!(
        shape(&workspace, cx),
        Split(
            Axis::Horizontal,
            vec![Tabs(vec![1, 2], 1), Tabs(vec![3], 3)]
        )
    );
    assert_eq!(active(&workspace, cx), status("Console 1", "2:1"));

    // A group with a single console has a title bar in place of tabs.
    click_tab(3, cx);
    assert_eq!(active(&workspace, cx), status("Console 3", "1:1"));
}

/// Presses the button that lists the tabs of the active console's group.
fn open_tab_list(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let console = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console is active").entity_id()
    });
    cx.run_until_parked();
    let shown = cx.update(|window, cx| {
        window.render_frame(cx);
        let shown = window.try_find(("tab-list", console)).is_some();
        if shown {
            window.click(("tab-list", console), cx);
        }
        shown
    });
    cx.run_until_parked();
    shown
}

#[gpui_kit::test]
fn the_tab_list_shows_the_tab_chosen_in_it(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert!(!open_tab_list(&workspace, cx), "a lone tab needs no list");
    press("new-console", cx);
    press("new-console", cx);

    assert!(open_tab_list(&workspace, cx));
    keys("down enter", cx);

    assert_eq!(shape(&workspace, cx), Tabs(vec![1, 2, 3], 1));
    assert_eq!(active(&workspace, cx), status("Console 1", "1:1"));
}

#[gpui_kit::test]
fn running_a_console_makes_it_the_active_one(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    press("new-console", cx);
    split_off(2, cx);
    assert_eq!(active(&workspace, cx), status("Console 2", "1:1"));

    // The leftmost Run button is the first console's.
    let run = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all("run")[0].bounds()
    });
    cx.simulate_click(run.center(), Modifiers::default());

    assert_eq!(active(&workspace, cx), status("Console 1", "1:1"));
}

#[gpui_kit::test]
fn a_fresh_window_restores_the_tabs_and_the_groups(cx: &mut TestAppContext) {
    let (first, cx) = open(cx);
    press("new-console", cx);
    press("new-console", cx);
    split_off(3, cx);
    let arrangement = Split(
        Axis::Horizontal,
        vec![Tabs(vec![1, 2], 2), Tabs(vec![3], 3)],
    );
    assert_eq!(shape(&first, cx), arrangement);
    let layout = first.read_with(cx, |workspace, cx| workspace.layout(cx));

    let (second, cx) = open(cx);
    cx.update(|window, cx| {
        second
            .update(cx, |workspace, cx| {
                workspace.restore(layout.clone(), window, cx)
            })
            .expect("the layout loads");
    });

    assert_eq!(shape(&second, cx), arrangement);
    // Console 1 was active in the fresh window and is not on screen in the layout.
    assert_eq!(active(&second, cx), status("Console 2", "1:1"));
    assert_eq!(
        second.read_with(cx, |workspace, cx| workspace.layout(cx).center),
        layout.center
    );
    // The restored tabs are live: they close, and numbering carries on.
    close(3, cx);
    press("new-console", cx);
    assert_eq!(shape(&second, cx), Tabs(vec![1, 2, 4], 4));
}
