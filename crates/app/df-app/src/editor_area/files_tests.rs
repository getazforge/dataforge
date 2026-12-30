//! Saving the consoles that edit a query file.

use std::fs;
use std::path::Path;
use std::time::Duration;

use df_sql::Dialect;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::backend::{Backend, Command};
use crate::explorer::tests::{dialog_open, press};
use crate::files::tests::{double_click, file};
use crate::notifications;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, click, open_in};

const SOURCE: &str = "fixture";
const NAME: &str = "a.sql";

fn start<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_in(Backend::disconnected(), Some(folder.0.clone()), cx)
}

/// A window with the file open in the second tab.
fn open_file<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = start(folder, cx);
    press("stripe-files", cx);
    double_click(file(SOURCE, NAME), cx);
    (workspace, cx)
}

/// Types at the caret of the tab just opened: the start of its text.
fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn pause(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn held(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// The titles of the notices so far.
fn notices(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        notices.map(|notice| notice.title.to_string()).collect()
    })
}

/// Clicks the action of the last notice.
fn act(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let log = notifications::log(cx);
        let last = log.read(cx).notices().last().cloned();
        let (_, run) = last.and_then(|notice| notice.action).expect("an action");
        run(window, cx);
    });
    cx.run_until_parked();
}

pub(crate) fn close_tab(number: u64, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", number), cx);
    });
    cx.run_until_parked();
}

/// The names of the consoles, by number, and the text of the active one.
pub(crate) fn tabs(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Vec<String>, String) {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let consoles = editors.consoles.values();
        let names = consoles.map(|console| console.panel.read(cx).name().to_string());
        let active = editors.active_console().expect("a console").read(cx);
        let text = active.editor().read(cx).value().to_string();
        (names.collect(), text)
    })
}

#[gpui_kit::test]
fn opening_a_file_sends_nothing_to_the_server(cx: &mut TestAppContext) {
    let folder = Folder::new("file-not-run");
    folder.query(SOURCE, NAME, "drop table t;");
    let (backend, mut commands) = Backend::fake();
    let (workspace, visual) = open_in(backend, Some(folder.0.clone()), cx);
    while commands.try_recv().is_ok() {}
    press("stripe-files", visual);
    double_click(file(SOURCE, NAME), visual);
    assert_eq!(tabs(&workspace, visual).1, "drop table t;");
    assert!(commands.try_recv().is_err());
    assert!(visual.simulate_close());

    // Nor does the tab restored by the next start.
    let (backend, mut commands) = Backend::fake();
    let (workspace, visual) = open_in(backend, Some(folder.0.clone()), cx);
    assert_eq!(tabs(&workspace, visual).0.len(), 2);
    while let Ok(command) = commands.try_recv() {
        assert!(!matches!(command, Command::Query(_)));
    }
}

#[gpui_kit::test]
fn edits_are_saved_when_the_typing_pauses(cx: &mut TestAppContext) {
    let folder = Folder::new("file-pause");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, cx) = open_file(&folder, cx);

    type_text("a", cx);
    cx.executor().advance_clock(Duration::from_millis(600));
    type_text("b", cx);
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert_eq!(held(&path), "one");

    pause(cx);
    assert_eq!(held(&path), "abone");
    assert!(notices(cx).is_empty());
}

#[gpui_kit::test]
fn closing_the_tab_or_the_window_saves_at_once(cx: &mut TestAppContext) {
    let folder = Folder::new("file-close");
    let path = folder.query(SOURCE, NAME, "one");
    let (workspace, visual) = open_file(&folder, cx);

    type_text("a", visual);
    close_tab(2, visual);
    assert_eq!(held(&path), "aone");
    assert_eq!(tabs(&workspace, visual).0, ["Console 1"]);

    double_click(file(SOURCE, NAME), visual);
    type_text("b", visual);
    assert!(visual.simulate_close());
    assert_eq!(held(&path), "baone");
}

#[gpui_kit::test]
fn quitting_saves_at_once(cx: &mut TestAppContext) {
    let folder = Folder::new("file-quit");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, visual) = open_file(&folder, cx);
    type_text("a", visual);

    cx.quit();

    assert_eq!(held(&path), "aone");
}

#[gpui_kit::test]
fn opening_and_closing_leaves_the_bytes_alone(cx: &mut TestAppContext) {
    const TEXT: &str = "\u{feff}select 'ñ';\r\n\tselect 2;\r\n\r\n";
    let folder = Folder::new("file-bytes");
    let path = folder.query(SOURCE, NAME, TEXT);
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    let (_, cx) = open_file(&folder, cx);

    close_tab(2, cx);

    assert_eq!(held(&path), TEXT);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
}

#[gpui_kit::test]
fn a_file_that_is_not_text_is_not_opened(cx: &mut TestAppContext) {
    let folder = Folder::new("file-binary");
    let path = folder.query(SOURCE, NAME, "");
    fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();

    let (workspace, cx) = open_file(&folder, cx);

    assert_eq!(tabs(&workspace, cx).0, ["Console 1"]);
    assert_eq!(notices(cx), ["a.sql not opened"]);
}

#[gpui_kit::test]
fn a_file_changed_on_disk_is_not_overwritten_until_the_user_says_so(cx: &mut TestAppContext) {
    let folder = Folder::new("file-conflict");
    let path = folder.query(SOURCE, NAME, "one");
    let (workspace, cx) = open_file(&folder, cx);
    folder.query(SOURCE, NAME, "theirs");

    for typed in ["a", "b", "c"] {
        type_text(typed, cx);
        pause(cx);
    }
    assert_eq!(held(&path), "theirs");
    assert_eq!(tabs(&workspace, cx).1, "abcone");
    assert_eq!(notices(cx), ["a.sql changed on disk"], "it is said once");

    act(cx);
    press("file-cancel", cx);
    assert_eq!(held(&path), "theirs");

    act(cx);
    press("file-write", cx);
    assert!(!dialog_open(cx));
    assert_eq!(held(&path), "abcone");

    // Saving goes on, and the next conflict is told again.
    type_text("d", cx);
    pause(cx);
    assert_eq!(held(&path), "abcdone");
    folder.query(SOURCE, NAME, "theirs");
    type_text("e", cx);
    pause(cx);
    assert_eq!(notices(cx).len(), 2);
}

#[gpui_kit::test]
fn the_files_version_can_be_loaded_and_undone(cx: &mut TestAppContext) {
    let folder = Folder::new("file-load");
    let path = folder.query(SOURCE, NAME, "one");
    let (workspace, cx) = open_file(&folder, cx);
    folder.query(SOURCE, NAME, "theirs");
    type_text("a", cx);
    pause(cx);

    act(cx);
    press("file-load", cx);
    assert_eq!(tabs(&workspace, cx).1, "theirs");
    pause(cx);
    assert_eq!(held(&path), "theirs");

    cx.simulate_keystrokes("secondary-z");
    assert_eq!(tabs(&workspace, cx).1, "aone");
}

#[gpui_kit::test]
fn a_tab_that_cannot_be_saved_asks_before_it_closes(cx: &mut TestAppContext) {
    let folder = Folder::new("file-close-conflict");
    let path = folder.query(SOURCE, NAME, "one");
    let (workspace, cx) = open_file(&folder, cx);
    folder.query(SOURCE, NAME, "theirs");
    type_text("a", cx);

    close_tab(2, cx);
    press("file-cancel", cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1", NAME]);

    close_tab(2, cx);
    press("file-discard", cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1"]);
    assert_eq!(held(&path), "theirs");

    double_click(file(SOURCE, NAME), cx);
    folder.query(SOURCE, NAME, "again");
    type_text("b", cx);
    close_tab(3, cx);
    press("file-write", cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1"]);
    assert_eq!(held(&path), "btheirs");
}

#[gpui_kit::test]
fn a_save_that_fails_is_told_once_and_tried_again(cx: &mut TestAppContext) {
    let folder = Folder::new("file-failure");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, cx) = open_file(&folder, cx);
    // A directory in its place fails to read, whoever runs the test.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    for typed in ["a", "b"] {
        type_text(typed, cx);
        pause(cx);
    }
    assert_eq!(notices(cx), ["a.sql not saved"]);

    fs::remove_dir(&path).unwrap();
    fs::write(&path, "one").unwrap();
    type_text("c", cx);
    pause(cx);
    assert_eq!(held(&path), "abcone");
}

#[gpui_kit::test]
fn a_tab_comes_back_with_its_file_and_what_it_holds_by_then(cx: &mut TestAppContext) {
    let folder = Folder::new("file-restart");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, visual) = open_file(&folder, cx);
    type_text("a", visual);
    assert!(visual.simulate_close());
    fs::write(&path, "written since").unwrap();

    let (workspace, cx) = start(&folder, cx);
    close_tab(1, cx);
    assert_eq!(
        tabs(&workspace, cx),
        (vec![NAME.to_owned()], "written since".to_owned())
    );
}

#[gpui_kit::test]
fn a_file_gone_by_the_restart_leaves_a_console_with_its_text(cx: &mut TestAppContext) {
    let folder = Folder::new("file-restart-gone");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, visual) = open_file(&folder, cx);
    assert!(visual.simulate_close());
    fs::remove_file(&path).unwrap();

    let (workspace, visual) = start(&folder, cx);
    let texts = workspace.read_with(visual, |workspace, cx| {
        let tabs = workspace.editors().read(cx).open_tabs(cx).into_iter();
        tabs.map(|open| (open.tab.text, open.file.is_some()))
            .collect::<Vec<_>>()
    });
    assert_eq!(texts, [(String::new(), false), ("one".to_owned(), false)]);
    assert_eq!(tabs(&workspace, visual).0, ["Console 1", "Console 2"]);
}

#[gpui_kit::test]
fn text_that_could_not_be_saved_survives_the_restart_in_a_console(cx: &mut TestAppContext) {
    let folder = Folder::new("file-restart-conflict");
    let path = folder.query(SOURCE, NAME, "one");
    let (_, visual) = open_file(&folder, cx);
    folder.query(SOURCE, NAME, "theirs");
    type_text("a", visual);
    assert!(visual.simulate_close());
    assert_eq!(held(&path), "theirs");

    let (workspace, cx) = start(&folder, cx);
    let saved = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).saved_tabs(cx)
    });
    assert_eq!(saved[1].text, "aone");
}

#[gpui_kit::test]
fn a_closed_tab_comes_back_with_its_file(cx: &mut TestAppContext) {
    let folder = Folder::new("file-reopen");
    let path = folder.query(SOURCE, NAME, "one");
    let (workspace, cx) = open_file(&folder, cx);
    close_tab(2, cx);

    let reopen = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let editors = workspace.read(cx).editors().clone();
            editors.update(cx, |editors, cx| editors.reopen_closed(window, cx));
        });
        cx.run_until_parked();
    };
    reopen(cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1", NAME]);
    type_text("a", cx);
    pause(cx);
    assert!(held(&path).contains('a'));
}

#[gpui_kit::test]
fn a_file_without_a_data_source_opens_in_the_dialect_last_chosen(cx: &mut TestAppContext) {
    const GONE: &str = "gone";
    let folder = Folder::new("file-dialect");
    let path = folder.query(GONE, NAME, "one");
    let (workspace, cx) = start(&folder, cx);
    let dialect = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let console = workspace.editors().read(cx).active_console();
            console.expect("a console").read(cx).dialect()
        })
    };
    press("stripe-files", cx);
    double_click(file(GONE, NAME), cx);
    assert_eq!(dialect(cx), Some(Dialect::Postgres));

    // The second of the menu.
    click("dialect", cx);
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    close_tab(2, cx);
    double_click(file(GONE, NAME), cx);

    assert_eq!(dialect(cx), Some(Dialect::MySql));
    assert_eq!(held(&path), "one");
}
