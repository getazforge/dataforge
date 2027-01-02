//! Pending changes of an open table: reverting, submitting and keeping their marks.

use df_core::CoreError;
use gpui_kit::TestAppContext;

use super::edit_tests::{cell, change, open, page, press, select, staged, submitted, value};
use super::tests::{click, enter, label, sent, shown};
use crate::backend::{BrowseCommand, Edited, Submitted};

#[gpui_kit::test]
fn revert_drops_every_pending_change(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    change("amy", 1, &mut commands, cx);
    select(&panel, 1, 0, cx);
    change("ben", 2, &mut commands, cx);
    assert_eq!(label("grid-pending", cx).as_deref(), Some("2 pending"));

    click("revert-changes", cx);
    let BrowseCommand::Revert(reply) = sent(&mut commands) else {
        panic!("expected a revert");
    };
    reply.send(Ok(())).expect("waits");

    assert_eq!(cell(&panel, 0, 0, cx), "ann");
    assert_eq!(cell(&panel, 1, 0, cx), "bob");
    assert!(!shown("pending-0-0", cx));
    assert!(!shown("grid-pending", cx));
}

#[gpui_kit::test]
fn a_failed_submit_keeps_the_marks_and_a_successful_one_clears_them(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    change("amy", 1, &mut commands, cx);

    press("secondary-enter", cx);
    let error = CoreError::UnexpectedResult("violates check constraint".into());
    submitted(&mut commands).send(Err(error)).expect("waits");

    let status = label("grid-status", cx).expect("a status line");
    assert!(status.contains("violates check constraint"), "{status}");
    assert_eq!(cell(&panel, 0, 0, cx), "amy");
    assert!(shown("pending-0-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));

    click("submit-changes", cx);
    let mut reloaded = page(&[], 0);
    reloaded.window.rows[0][0] = value("amy");
    let reloaded = Submitted::Reloaded(reloaded);
    submitted(&mut commands).send(Ok(reloaded)).expect("waits");

    assert_eq!(cell(&panel, 0, 0, cx), "amy");
    assert!(!shown("pending-0-0", cx));
    assert!(!shown("grid-pending", cx));
    assert_eq!(label("grid-status", cx).as_deref(), Some(""));
}

#[gpui_kit::test]
fn a_submit_whose_reload_fails_still_clears_the_marks(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    change("amy", 1, &mut commands, cx);

    press("secondary-enter", cx);
    let failed = Submitted::ReloadFailed("connection lost".into());
    submitted(&mut commands).send(Ok(failed)).expect("waits");

    assert_eq!(cell(&panel, 0, 0, cx), "amy");
    assert!(!shown("pending-0-0", cx));
    let status = label("grid-status", cx).expect("a status line");
    assert!(status.contains("connection lost"), "{status}");
}

#[gpui_kit::test]
fn submit_commits_the_open_editor_first(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    change("amy", 1, &mut commands, cx);
    select(&panel, 1, 0, cx);
    cx.simulate_input("ben");

    click("submit-changes", cx);
    let (edit, reply) = staged(&mut commands);
    assert_eq!(edit.value, value("ben").into());
    assert!(commands.next().is_none());
    reply.send(Ok(Edited::Staged(2))).expect("waits");
    cx.run_until_parked();

    submitted(&mut commands);
}

#[gpui_kit::test]
fn pending_cells_stay_marked_after_a_filter(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    click("grid-where", cx);
    enter(cx);
    let BrowseCommand::ApplyFilter(_, _, reply) = sent(&mut commands) else {
        panic!("expected the filter to be applied");
    };
    reply.send(Ok(page(&[(1, 0, "ben")], 1))).expect("waits");

    assert_eq!(cell(&panel, 1, 0, cx), "ben");
    assert!(shown("pending-1-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}
