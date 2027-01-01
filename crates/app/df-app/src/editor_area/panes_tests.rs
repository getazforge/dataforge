//! One console in two panes, and the tabs of each.

use df_core::workspace::{SavedSplit, WorkspaceStore};
use gpui_kit::component::input::{EditorState, Position};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Axis, Entity, Focusable, TestAppContext, VisualTestContext};

use super::PaneCommand::{Move, SplitDown, SplitRight};
use super::tests::Shape::{Split, Tabs};
use super::tests::{active, close, press, shape, status};
use crate::backend::{Backend, Command, QueryCommand};
use crate::palette::tests::keys;
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, enabled_commands, open, open_in, write};

/// Both editors of the active console: its own, and the second view's.
pub(super) fn views(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> [Entity<EditorState>; 2] {
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let console = &editors.consoles[&editors.active.expect("an active console")];
        let second = console.second.as_ref().expect("a second view");
        [
            console.panel.read(cx).first_editor().clone(),
            second.panel.read(cx).editor().clone(),
        ]
    })
}

fn texts(views: &[Entity<EditorState>; 2], cx: &mut VisualTestContext) -> [String; 2] {
    cx.run_until_parked();
    views
        .each_ref()
        .map(|view| view.read_with(cx, |view, _| view.value().to_string()))
}

fn caret(view: &Entity<EditorState>, cx: &mut VisualTestContext) -> (u32, u32) {
    view.read_with(cx, |view, _| {
        let at = view.cursor_position();
        (at.line, at.character)
    })
}

/// Puts the user in `view`, at this place.
pub(super) fn go_to(
    view: &Entity<EditorState>,
    line: u32,
    column: u32,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        view.focus_handle(cx).focus(window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_cursor_position(Position::new(line, column), window, cx);
        });
    });
    cx.run_until_parked();
}

/// Typed a key at a time, as a user does.
pub(super) fn type_text(text: &str, cx: &mut VisualTestContext) {
    for key in text.chars() {
        cx.simulate_input(&key.to_string());
        cx.run_until_parked();
    }
}

pub(super) fn run(
    command: super::PaneCommand,
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        let editors = workspace.read(cx).editors().clone();
        editors.update(cx, |editors, cx| editors.run_in_panes(command, window, cx));
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

const TEXT: &str = "one\ntwo\nthree";

#[gpui_kit::test]
fn what_is_typed_in_either_view_shows_in_both_and_each_keeps_its_caret(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, TEXT, cx);
    run(SplitRight, &workspace, cx);
    assert_eq!(
        shape(&workspace, cx),
        Split(Axis::Horizontal, vec![Tabs(vec![1], 1), Tabs(vec![1], 1)])
    );
    let views = views(&workspace, cx);
    let [first, second] = &views;
    go_to(first, 2, 5, cx);
    go_to(second, 0, 3, cx);

    type_text(" é\nmore", cx);
    let text = "one é\nmore\ntwo\nthree";
    assert_eq!(texts(&views, cx), [text, text]);
    assert_eq!(caret(second, cx), (1, 4));
    assert_eq!(active(&workspace, cx), status("Console 1", "2:5"));

    // Back in the first, the caret is after the same word.
    cx.update(|window, cx| first.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();
    assert_eq!(caret(first, cx), (3, 5));
    assert_eq!(active(&workspace, cx), status("Console 1", "4:6"));
    type_text("!", cx);
    let text = "one é\nmore\ntwo\nthree!";
    assert_eq!(texts(&views, cx), [text, text]);
    assert_eq!(caret(second, cx), (1, 4));
}

#[gpui_kit::test]
fn there_is_one_undo_history(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, TEXT, cx);
    run(SplitDown, &workspace, cx);
    let views = views(&workspace, cx);
    let [first, second] = &views;
    go_to(first, 0, 3, cx);
    type_text("abc", cx);
    go_to(second, 2, 5, cx);
    type_text("xyz", cx);

    // A word is one step from either view, as it is with one.
    keys("ctrl-z", cx);
    assert_eq!(texts(&views, cx), ["oneabc\ntwo\nthree"; 2]);
    assert_eq!(caret(second, cx), (2, 5));
    keys("ctrl-z", cx);
    assert_eq!(texts(&views, cx), [TEXT; 2]);
    assert_eq!(caret(second, cx), (0, 3));
    go_to(first, 0, 0, cx);
    keys("ctrl-y", cx);
    assert_eq!(texts(&views, cx), ["oneabc\ntwo\nthree"; 2]);

    // The first view's tab may be behind another one.
    press("new-console", cx);
    assert_eq!(
        shape(&workspace, cx),
        Split(Axis::Vertical, vec![Tabs(vec![1, 2], 2), Tabs(vec![1], 1)])
    );
    go_to(second, 2, 5, cx);
    keys("ctrl-z", cx);
    assert_eq!(texts(&views, cx), [TEXT; 2]);
}

#[gpui_kit::test]
fn both_views_run_on_the_one_session(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, None, cx);
    write(&workspace, "select 1;\nselect 2;", cx);
    run(SplitRight, &workspace, cx);
    let views = views(&workspace, cx);
    go_to(&views[0], 0, 0, cx);
    go_to(&views[1], 1, 0, cx);

    // The button of the first pane runs what is under that pane's caret.
    for (button, expected) in [(0, "select 1"), (1, "select 2")] {
        let run = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("run")[button].bounds()
        });
        cx.simulate_click(run.center(), Default::default());
        cx.run_until_parked();
        let sent =
            std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
                Command::Query(QueryCommand::Run { console, sql, .. }) => Some((console, sql)),
                _ => None,
            });
        let (console, sql) = sent.expect("a run");
        assert_eq!((console, sql.trim_end_matches(';')), (1, expected));
    }
}

#[gpui_kit::test]
fn closing_either_tab_leaves_the_console_as_the_other_was(cx: &mut TestAppContext) {
    for closes_first in [true, false] {
        let (backend, mut commands) = Backend::fake();
        let (workspace, cx) = open_in(backend, None, cx);
        write(&workspace, TEXT, cx);
        run(SplitRight, &workspace, cx);
        let views = views(&workspace, cx);
        go_to(&views[0], 1, 1, cx);
        go_to(&views[1], 2, 2, cx);

        if closes_first {
            close(1, cx);
        } else {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.click(("close-view", 1u64), cx);
            });
        }

        assert_eq!(shape(&workspace, cx), Tabs(vec![1], 1));
        let left = if closes_first { "3:3" } else { "2:2" };
        assert_eq!(active(&workspace, cx), status("Console 1", left));
        let closed = std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::Query(QueryCommand::Close(_))));
        assert!(!closed, "the session goes on");
        // It is an ordinary tab again, that splits and closes.
        run(SplitDown, &workspace, cx);
        assert_eq!(
            shape(&workspace, cx),
            Split(Axis::Vertical, vec![Tabs(vec![1], 1), Tabs(vec![1], 1)])
        );
    }
}

#[gpui_kit::test]
fn a_tab_moves_to_the_other_pane_and_an_empty_pane_goes(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let offered = |workspace: &_, cx: &mut VisualTestContext| {
        let enabled = enabled_commands(workspace, cx);
        ["Split right", "Split down", "Move to the other pane"]
            .map(|title| enabled.contains(&title))
    };
    assert_eq!(offered(&workspace, cx), [true, true, false]);
    run(SplitRight, &workspace, cx);
    // Both panes show the console already.
    assert_eq!(offered(&workspace, cx), [false, false, false]);

    press("new-console", cx);
    assert_eq!(offered(&workspace, cx), [false, false, true]);
    run(Move, &workspace, cx);
    assert_eq!(
        shape(&workspace, cx),
        Split(
            Axis::Horizontal,
            vec![Tabs(vec![1, 2], 2), Tabs(vec![1], 1)]
        )
    );
    assert_eq!(active(&workspace, cx), status("Console 2", "1:1"));

    // Console 1 stays in the second pane alone, and leaves it.
    close(1, cx);
    super::tests::click_tab(1, cx);
    run(Move, &workspace, cx);
    assert_eq!(shape(&workspace, cx), Tabs(vec![2, 1], 1));
}

#[gpui_kit::test]
fn the_panes_and_their_tabs_come_back(cx: &mut TestAppContext) {
    let folder = Folder::new("panes");
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    write(&workspace, TEXT, cx);
    press("new-console", cx);
    run(SplitDown, &workspace, cx);
    press("new-console", cx);
    let panes = || {
        Split(
            Axis::Vertical,
            vec![Tabs(vec![1, 2], 2), Tabs(vec![2, 3], 3)],
        )
    };
    assert_eq!(shape(&workspace, cx), panes());

    assert!(cx.simulate_close(), "the window closes");
    let store = WorkspaceStore::new(&folder.0);
    let split = SavedSplit {
        down: true,
        panes: [vec![0, 1], vec![1, 2]],
    };
    assert_eq!(store.load_split(DEFAULT_PROJECT).unwrap(), Some(split));
    assert_eq!(store.load_tabs(DEFAULT_PROJECT).unwrap().len(), 3);

    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    assert_eq!(
        shape(&workspace, cx),
        Split(
            Axis::Vertical,
            vec![Tabs(vec![1, 2], 1), Tabs(vec![2, 3], 2)]
        )
    );
    assert_eq!(active(&workspace, cx), status("Console 1", "1:1"));
}

#[gpui_kit::test]
fn a_split_that_names_missing_tabs_is_one_pane(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    for panes in [[vec![0], vec![7]], [vec![], vec![0]]] {
        let split = SavedSplit { down: false, panes };
        cx.update(|window, cx| {
            let editors = workspace.read(cx).editors().clone();
            editors.update(cx, |editors, cx| editors.restore_split(&split, window, cx));
        });
        assert_eq!(shape(&workspace, cx), Tabs(vec![1], 1));
    }
}
