//! The history popup, and the history kept from one run of the app to the next.

use std::time::{Duration, UNIX_EPOCH};

use df_core::workspace::{HistoryEntry, HistoryOutcome, WorkspaceStore};
use gpui_kit::component::input::{EditorState, Position};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::popup::HistoryPopup;
use crate::backend::Backend;
use crate::explorer::tests::dialog_open;
use crate::output::log::clock;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, click, open, open_in};

fn entry(data_source: &str, sql: &str, outcome: HistoryOutcome) -> HistoryEntry {
    HistoryEntry {
        sql: sql.to_owned(),
        started_at: UNIX_EPOCH + Duration::from_secs(3723),
        duration: Duration::from_millis(5),
        data_source: data_source.to_owned(),
        outcome,
    }
}

const ONE_ROW: HistoryOutcome = HistoryOutcome::Succeeded {
    rows: 1,
    has_more: false,
};

/// The data source the first console is on.
fn source(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).backend().source_name()
    })
}

fn editor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    })
}

fn record(entries: Vec<HistoryEntry>, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let history = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).history().clone()
    });
    history.update(cx, |history, cx| {
        for entry in entries {
            history.push(entry);
        }
        cx.notify();
    });
}

/// Three statements on the console's source, one on another between them.
fn record_some(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let here = source(workspace, cx);
    let entries = vec![
        entry(&here, "select 'first'", ONE_ROW),
        entry("elsewhere", "select 'other'", ONE_ROW),
        entry(&here, "select *\nfrom second", HistoryOutcome::Failed),
        entry(
            &here,
            "select 'Third'",
            HistoryOutcome::Succeeded {
                rows: 500,
                has_more: true,
            },
        ),
    ];
    record(entries, workspace, cx);
}

fn show(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("secondary-alt-e");
    cx.run_until_parked();
}

fn popup(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<HistoryPopup> {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let console = console.expect("a console").read(cx);
        console.history_dialog().expect("opened").popup.clone()
    })
}

/// The statements and outcomes listed, each with the local time it ran at.
fn listed(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let popup = popup(workspace, cx);
    let time = format!(" | {} | ", clock(UNIX_EPOCH + Duration::from_secs(3723)));
    let rows = popup.read_with(cx, |popup, _| popup.listed());
    rows.iter().map(|row| row.replace(&time, " | ")).collect()
}

fn previewed(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    let popup = popup(workspace, cx);
    popup.read_with(cx, |popup, cx| popup.previewed(cx))
}

/// The editor's text after `keys` in a popup opened with the caret after `select `.
fn pasted(keys: &str, cx: &mut TestAppContext) -> String {
    let (workspace, cx) = open(cx);
    record_some(&workspace, cx);
    let editor = editor(&workspace, cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_value("select ;", window, cx);
            editor.set_cursor_position(Position::new(0, 7), window, cx);
        });
    });
    show(cx);

    if keys.is_empty() {
        click("history-paste", cx);
    } else {
        cx.simulate_keystrokes(keys);
    }
    cx.run_until_parked();

    assert!(!dialog_open(cx));
    // The keyboard is back in the console.
    cx.simulate_input("!");
    editor.read_with(cx, |editor, _| editor.value().to_string())
}

#[gpui_kit::test]
fn lists_the_data_sources_statements_newest_first(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    record_some(&workspace, cx);

    show(cx);

    assert!(dialog_open(cx));
    assert_eq!(
        listed(&workspace, cx),
        [
            "select 'Third' | 500+ rows",
            "select * | failed",
            "select 'first' | 1 row",
        ]
    );
    assert_eq!(previewed(&workspace, cx).as_deref(), Some("select 'Third'"));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(
        previewed(&workspace, cx).as_deref(),
        Some("select *\nfrom second")
    );
}

#[gpui_kit::test]
fn typing_narrows_the_list(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    record_some(&workspace, cx);
    show(cx);

    // The match is in the second line, and ignores case.
    cx.simulate_input("FROM sec");
    cx.run_until_parked();

    assert_eq!(listed(&workspace, cx), ["select * | failed"]);
    assert_eq!(
        previewed(&workspace, cx).as_deref(),
        Some("select *\nfrom second")
    );
}

#[gpui_kit::test]
fn a_run_that_ends_while_the_popup_is_open_is_listed(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    show(cx);
    assert!(listed(&workspace, cx).is_empty());

    let here = source(&workspace, cx);
    record(vec![entry(&here, "select 1", ONE_ROW)], &workspace, cx);
    cx.run_until_parked();

    assert_eq!(listed(&workspace, cx), ["select 1 | 1 row"]);
}

#[gpui_kit::test]
fn enter_pastes_the_highlighted_statement_at_the_caret(cx: &mut TestAppContext) {
    assert_eq!(pasted("down enter", cx), "select select *\nfrom second!;");
}

#[gpui_kit::test]
fn the_paste_button_pastes_at_the_caret(cx: &mut TestAppContext) {
    assert_eq!(pasted("", cx), "select select 'Third'!;");
}

#[gpui_kit::test]
fn escape_closes_and_pastes_nothing(cx: &mut TestAppContext) {
    assert_eq!(pasted("escape", cx), "select !;");
}

#[gpui_kit::test]
fn clearing_asks_first_and_leaves_the_other_data_sources(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    record_some(&workspace, cx);
    let kept = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let history = workspace.editors().read(cx).history().read(cx);
            history.entries().len()
        })
    };
    show(cx);
    click("history-clear", cx);
    assert_eq!(kept(cx), 4);

    click("layout-submit", cx);

    assert!(!dialog_open(cx));
    assert_eq!(kept(cx), 1);
}

#[gpui_kit::test]
fn the_history_survives_closing_the_window(cx: &mut TestAppContext) {
    let folder = Folder::new("history");
    let entries = vec![
        entry("dfaudit-pg-a", "select 1", ONE_ROW),
        entry("elsewhere", "select x", HistoryOutcome::Failed),
    ];
    let (first, visual) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    record(entries.clone(), &first, visual);
    assert!(visual.simulate_close(), "the window closes");

    let store = WorkspaceStore::new(&folder.0);
    assert_eq!(store.load_history("default").unwrap().entries(), entries);
    let (second, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    let restored = second.read_with(cx, |workspace, cx| {
        let history = workspace.editors().read(cx).history();
        history.read(cx).entries().to_vec()
    });
    assert_eq!(restored, entries);
}
