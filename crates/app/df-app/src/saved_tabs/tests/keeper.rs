//! What is in the store while the window stays open, as a crash would leave it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use df_core::{ScriptRun, StatementResult, TxState};
use df_driver_api::ExecOutcome;

use super::*;
use crate::backend::{QueryCommand, RunReport};
use crate::data_sources::tests::{click as press, type_text};

fn wait(seconds: u64, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

fn texts(folder: &Folder) -> Vec<String> {
    let tabs = folder.store().load(PROJECT).unwrap();
    tabs.into_iter().map(|tab| tab.text).collect()
}

/// Makes a later write to the file show in [`written_at`].
fn age(path: &Path) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH).unwrap();
}

fn written_at(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[gpui_kit::test]
fn typed_text_is_saved_while_the_window_is_open(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-typed");
    let (_, cx) = folder.open(cx);

    type_text("select 1", cx);
    wait(1, cx);
    assert!(!folder.store().is_saved(PROJECT), "the typing may go on");
    wait(1, cx);

    assert_eq!(texts(&folder), ["select 1"]);
}

#[gpui_kit::test]
fn typing_without_a_pause_is_saved_too(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-typing");
    let (_, cx) = folder.open(cx);

    for _ in 0..5 {
        type_text("a", cx);
        wait(1, cx);
    }

    assert_eq!(texts(&folder), ["aaaaa"]);
}

#[gpui_kit::test]
fn opened_and_closed_tabs_are_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-tabs");
    let (_, cx) = folder.open(cx);
    type_text("select 1", cx);

    press("new-console", cx);
    type_text("select 2", cx);
    wait(2, cx);
    assert_eq!(texts(&folder), ["select 1", "select 2"]);

    press(("close-console", 1_u64), cx);
    wait(2, cx);
    assert_eq!(texts(&folder), ["select 2"]);
}

#[gpui_kit::test]
fn an_executed_statement_and_the_docks_are_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-history");
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_in(backend, Some(folder.0.clone()), cx);
    type_text("select 1", cx);
    click("run", cx);
    cx.run_until_parked();
    let reply = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Query(QueryCommand::Run { reply, .. }) => Some(reply),
        _ => None,
    });
    let result = StatementResult {
        span: 0..8,
        sql: "select 1".to_owned(),
        line: 1,
        outcome: Ok(ExecOutcome::Command { rows_affected: 0 }),
        started_at: UNIX_EPOCH,
        elapsed: Duration::ZERO,
        notices: Vec::new(),
    };
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: vec![result],
            not_run: 0,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    let _ = reply.expect("the console sent its run").send(Ok(report));
    click("toggle-explorer", cx);
    wait(2, cx);

    let history = folder.store().load_history(PROJECT).unwrap();
    assert_eq!(history.entries()[0].sql, "select 1");
    let docks = folder.store().load_docks(PROJECT).unwrap();
    assert!(!docks.expect("the docks are saved").left.open);

    // Later changes keep the history without writing it again.
    type_text(";", cx);
    wait(2, cx);
    assert_eq!(folder.store().load_history(PROJECT).unwrap(), history);
}

#[gpui_kit::test]
fn nothing_is_written_while_nothing_changes(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-idle");
    let (_, cx) = folder.open(cx);
    wait(60, cx);
    assert!(!folder.store().is_saved(PROJECT), "opening changes nothing");

    type_text("select 1", cx);
    wait(2, cx);
    let path = folder.file();
    age(&path);
    wait(60, cx);
    assert_eq!(written_at(&path), UNIX_EPOCH);

    // Back to what is saved before the pause ends.
    type_text("x", cx);
    cx.simulate_keystrokes("backspace");
    wait(10, cx);
    assert_eq!(written_at(&path), UNIX_EPOCH);
}

#[gpui_kit::test]
fn a_file_that_did_not_load_is_not_saved_over_while_open(cx: &mut TestAppContext) {
    let folder = Folder::new("keep-damaged");
    let path = folder.file();
    fs::write(&path, DAMAGED).unwrap();
    let (_, cx) = folder.open(cx);

    type_text("select 1", cx);
    wait(10, cx);

    assert_eq!(fs::read_to_string(&path).unwrap(), DAMAGED);
}
