//! Cloning rows of an open table against the fake backend. What a clone holds is the
//! core's side, tested with the staging.

use gpui_kit::TestAppContext;
use gpui_kit::component::table::TableSelection;

use super::row_tests::{add_row, answer, cells, open, page, select, selected, staged, typed};
use super::tests::{label, sent, shown};
use crate::backend::{BrowseCommand, Edited, Original, Staging};

const CLONE: &str = "secondary-d";

fn cloned(staging: Staging) -> Original {
    let Staging::Clone(original) = staging else {
        panic!("expected a clone, got {staging:?}");
    };
    original
}

#[gpui_kit::test]
fn a_clone_comes_last_and_is_selected(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(1, 1), cx);

    cx.simulate_keystrokes(CLONE);
    cx.run_until_parked();
    let (staging, reply) = staged(&mut commands);
    let Original::Held(at) = cloned(staging) else {
        panic!("expected the row on the server");
    };
    assert_eq!(at.row, 1);
    answer(reply, page(1, &[], vec![typed("mood", "ok")]), cx);

    assert_eq!(cells(&panel, cx)[2], ["DEFAULT", "ok"]);
    assert_eq!(selected(&panel, cx), TableSelection::Cell(2, 0));
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}

#[gpui_kit::test]
fn a_deleted_row_can_be_cloned(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Row(0), cx);
    cx.simulate_keystrokes("secondary-y");
    cx.run_until_parked();
    let (_, reply) = staged(&mut commands);
    answer(reply, page(1, &[0], Vec::new()), cx);

    cx.simulate_keystrokes(CLONE);
    cx.run_until_parked();

    let (staging, _reply) = staged(&mut commands);
    assert!(matches!(cloned(staging), Original::Held(at) if at.row == 0));
}

#[gpui_kit::test]
fn a_new_row_can_be_cloned(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);

    cx.simulate_keystrokes(CLONE);
    cx.run_until_parked();

    let (staging, _reply) = staged(&mut commands);
    assert!(matches!(cloned(staging), Original::New(0)));
}

#[gpui_kit::test]
fn cloning_waits_for_the_value_being_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);
    cx.simulate_input("amy");

    cx.simulate_keystrokes(CLONE);
    cx.run_until_parked();
    let BrowseCommand::EditCell(_, reply) = sent(&mut commands) else {
        panic!("expected the edit first");
    };
    assert!(commands.next().is_none());
    reply.send(Ok(Edited::Staged(1))).expect("waits");
    cx.run_until_parked();

    let (staging, _reply) = staged(&mut commands);
    assert!(matches!(cloned(staging), Original::Held(at) if at.row == 0));
}
