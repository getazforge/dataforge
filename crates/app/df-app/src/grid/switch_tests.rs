//! The prompt before another table takes a grid with pending changes.

use df_core::CoreError;
use gpui_kit::component::WindowExt;
use gpui_kit::component::table::TableSelection;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::row_tests::{add_row, cells, open, page, select};
use super::tests::{Commands, click, label, sent, shown, table_named};
use crate::backend::{BrowseCommand, Edited, Submitted};

fn open_other(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) {
    panel.update(cx, |panel, cx| panel.open_table(table_named("u"), cx));
    cx.run_until_parked();
}

fn name(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> String {
    let name = panel.read_with(cx, |panel, cx| panel.table_name(cx));
    name.expect("a table is open").to_string()
}

fn asked(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn opened_other(commands: &mut Commands) {
    let BrowseCommand::OpenTable(schema, table, _) = sent(commands) else {
        panic!("expected the other table to be opened");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "u"));
}

/// A grid on `s.t` with one new row, asked to show `s.u`.
fn asking(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    open_other(&panel, cx);
    assert!(asked(cx));
    assert_eq!(
        label("switch-question", cx).as_deref(),
        Some("s.t has pending changes")
    );
    assert!(commands.next().is_none());
    (panel, commands, cx)
}

#[gpui_kit::test]
fn cancel_keeps_the_table_and_its_changes(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = asking(cx);

    click("switch-cancel", cx);

    assert!(!asked(cx));
    assert!(commands.next().is_none());
    assert_eq!(name(&panel, cx), "s.t");
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}

#[gpui_kit::test]
fn discard_opens_the_other_table(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = asking(cx);

    click("switch-discard", cx);

    assert!(!asked(cx));
    opened_other(&mut commands);
    assert_eq!(name(&panel, cx), "s.u");
    assert!(!shown("grid-pending", cx));
}

#[gpui_kit::test]
fn submit_opens_the_other_table_once_the_server_has_kept_the_changes(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = asking(cx);

    click("switch-submit", cx);
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };
    assert!(commands.next().is_none());
    assert_eq!(name(&panel, cx), "s.t");
    let reloaded = Submitted::Reloaded(page(0, &[], Vec::new()));
    reply.send(Ok(reloaded)).expect("waits");
    cx.run_until_parked();

    opened_other(&mut commands);
    assert_eq!(name(&panel, cx), "s.u");
}

#[gpui_kit::test]
fn changes_kept_but_not_read_again_still_open_the_other_table(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = asking(cx);
    click("switch-submit", cx);
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };

    reply
        .send(Ok(Submitted::ReloadFailed("connection lost".into())))
        .expect("waits");
    cx.run_until_parked();

    opened_other(&mut commands);
}

#[gpui_kit::test]
fn a_failed_submit_keeps_the_table_and_shows_why(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = asking(cx);
    click("switch-submit", cx);
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };

    let error = CoreError::UnexpectedResult("violates not-null constraint".into());
    reply.send(Err(error)).expect("waits");

    let status = label("grid-status", cx).expect("a status line");
    assert!(status.contains("violates not-null constraint"), "{status}");
    assert!(commands.next().is_none());
    assert_eq!(name(&panel, cx), "s.t");
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}

#[gpui_kit::test]
fn an_edit_on_its_way_is_asked_about_and_submitted_after_it(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);
    cx.simulate_input("amy");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let BrowseCommand::EditCell(_, edit) = sent(&mut commands) else {
        panic!("expected the edit");
    };

    open_other(&panel, cx);
    click("switch-submit", cx);
    assert!(commands.next().is_none());
    edit.send(Ok(Edited::Staged(1))).expect("waits");
    cx.run_until_parked();

    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };
    reply
        .send(Ok(Submitted::Reloaded(page(0, &[], Vec::new()))))
        .expect("waits");
    cx.run_until_parked();
    opened_other(&mut commands);
}

#[gpui_kit::test]
fn submit_during_a_submit_opens_the_table_when_that_one_is_done(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    click("submit-changes", cx);
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };

    open_other(&panel, cx);
    click("switch-submit", cx);
    assert!(commands.next().is_none());
    reply
        .send(Ok(Submitted::Reloaded(page(0, &[], Vec::new()))))
        .expect("waits");
    cx.run_until_parked();

    opened_other(&mut commands);
    assert_eq!(name(&panel, cx), "s.u");
}

#[gpui_kit::test]
fn opening_the_same_table_keeps_its_changes_without_asking(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);

    panel.update(cx, |panel, cx| panel.open_table(table_named("t"), cx));

    assert!(!asked(cx));
    assert!(commands.next().is_none());
    assert_eq!(cells(&panel, cx).len(), 3);
}
