//! The views, the comments, the notes and the menus of the diagram.

use df_core::diagram::{Comments, Described, Diagram};
use df_core::{CoreError, ObjectKind};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, point, px};

use super::notes::free_cell;
use super::tests::{asked, card, cell, close, drag, draw, panels, shop, table};
use crate::backend::{BrowseCommand, Command};
use crate::data_sources::tests::type_text;
use crate::explorer::tests::{
    Commands, choose, dialog_open, label, objects, open_listing, press, schema_id,
};
use crate::workspace::Workspace;

/// A table with a comment of its own and one of its column `note`, a table that points to
/// it, and a view.
fn commented() -> Diagram {
    let comments = Comments {
        own: Some("Who buys".to_owned()),
        columns: [("note".to_owned(), "Free text".to_owned())].into(),
    };
    let mut customers = Described {
        comments,
        ..table("customers", &[])
    };
    // A name that no other card has.
    customers.details.columns[0].name = "customer".to_owned();
    customers.details.keys[0].columns = vec!["customer".to_owned()];
    let mut view = Described {
        kind: ObjectKind::View,
        ..table("v", &[])
    };
    view.details.keys.clear();
    Diagram::from_tables("s", vec![customers, table("orders", &["customers"]), view])
}

fn open(
    diagram: Diagram,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "diagram", cx);
    let (_, reply) = asked(&mut commands, cx).expect("the schema is read");
    reply.send(Ok(diagram)).expect("the tab waits");
    draw(cx);
    (workspace, commands, cx)
}

/// Whether each of these is on screen.
fn drawn(ids: &[&'static str], cx: &mut VisualTestContext) -> Vec<bool> {
    let shown = ids.iter().map(|id| label(id, cx).is_some());
    shown.collect()
}

fn menu_of(target: impl Into<ElementId>, cx: &mut VisualTestContext) {
    draw(cx);
    let target = target.into();
    cx.update(|window, cx| window.right_click(target, cx));
    draw(cx);
}

fn note(index: usize, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    cx.update(|window, _| {
        let note = window.try_find(("diagram-note", index))?;
        note.label().map(str::to_owned)
    })
}

fn write_note(text: &str, cx: &mut VisualTestContext) {
    press("diagram-add-note", cx);
    type_text(text, cx);
    press("layout-submit", cx);
}

/// The script sent to run and where its result goes, if there is one.
fn script(
    commands: &mut Commands,
) -> Option<(String, tokio::sync::oneshot::Sender<Result<(), CoreError>>)> {
    std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::RunScript(script, reply)) => {
            Some((script.script().to_owned(), reply))
        }
        _ => None,
    })
}

#[gpui_kit::test]
fn each_toggle_hides_what_it_names(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(commented(), cx);
    let parts = [
        "customer",
        "customers_id",
        "diagram-comment",
        "diagram-column-comment",
    ];
    assert!(card(2, cx).is_some(), "the view has a card");
    assert_eq!(label("diagram-comment", cx).as_deref(), Some("Who buys"));
    assert_eq!(
        label("diagram-column-comment", cx).as_deref(),
        Some("Free text")
    );
    for (toggle, left) in [
        ("diagram-keys", [false, true, true, true]),
        ("diagram-others", [true, false, true, false]),
        ("diagram-comments", [true, true, false, false]),
    ] {
        let before = card(0, cx).expect("the card is drawn").size.height;
        press(toggle, cx);
        assert_eq!(drawn(&parts, cx), left, "{toggle}");
        let without = card(0, cx).expect("the card is drawn").size.height;
        assert!(without < before, "{toggle}: the card is smaller");
        press(toggle, cx);
        assert_eq!(drawn(&parts, cx), [true; 4], "{toggle}");
    }
    press("diagram-keys", cx);
    press("diagram-others", cx);
    assert_eq!(drawn(&parts[..2], cx), [false, false]);
    let named = cx.update(|window, _| window.try_find(("diagram-line", 0_usize)).is_some());
    assert!(!named, "the line names columns that are not there");
}

#[gpui_kit::test]
fn removing_a_card_removes_its_lines(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(shop(), cx);
    let lines = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, _| {
            let line = |at: &usize| window.try_find(("diagram-line", *at)).is_some();
            (0..5).filter(line).count()
        })
    };
    assert_eq!(lines(cx), 3);
    menu_of(("diagram-card", 0_usize), cx);
    press("remove-card", cx);
    assert!(card(1, cx).is_some() && card(2, cx).is_none());
    assert_eq!(lines(cx), 1, "the one from `staff` to itself");
    assert!(script(&mut commands).is_none(), "the table stays");
}

#[gpui_kit::test]
fn a_view_offers_no_new_column(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(commented(), cx);
    for (index, offered) in [(0_usize, true), (2, false)] {
        menu_of(("diagram-card", index), cx);
        let has = |id: &'static str, cx: &mut VisualTestContext| {
            cx.update(|window, _| window.try_find(id).is_some())
        };
        assert!(has("remove-card", cx));
        assert_eq!(has("new-column", cx), offered);
        cx.simulate_keystrokes("escape");
    }
}

#[gpui_kit::test]
fn a_note_is_written_moved_edited_and_asked_about(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(shop(), cx);
    press("diagram-add-note", cx);
    press("layout-submit", cx);
    assert!(dialog_open(cx), "a note says something");
    press("layout-cancel", cx);
    assert_eq!(note(0, cx), None);

    write_note("Ask about staff", cx);
    assert_eq!(note(0, cx).as_deref(), Some("Ask about staff"));

    let bounds = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, _| window.find(("diagram-note", 0_usize)).bounds())
    };
    let before = bounds(cx);
    let from = before.origin + point(px(20.), px(10.));
    // To the place of the first card, which takes the note's.
    let to = card(0, cx).expect("the card is drawn").origin + point(px(20.), px(10.));
    cx.update(|window, cx| window.drag(from, to, cx));
    assert_ne!(bounds(cx).origin, before.origin);
    assert_eq!(card(0, cx).map(|card| card.left()), Some(before.left()));

    menu_of(("diagram-note", 0_usize), cx);
    press("edit-note", cx);
    type_text("Done", cx);
    press("layout-submit", cx);
    assert_eq!(note(0, cx).as_deref(), Some("Done"));

    let panel = panels(&workspace, cx).remove(0);
    close(&panel, cx);
    assert!(label("pending-question", cx).is_some());
    press("pending-cancel", cx);
    assert!(note(0, cx).is_some());
}

#[gpui_kit::test]
fn the_canvas_menu_adds_a_note_and_the_notes_removes_it(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(shop(), cx);
    menu_of("diagram-canvas", cx);
    press("add-note", cx);
    type_text("Here", cx);
    press("layout-submit", cx);
    assert_eq!(note(0, cx).as_deref(), Some("Here"));

    menu_of(("diagram-note", 0_usize), cx);
    press("remove-note", cx);
    assert_eq!(note(0, cx), None);
    let panel = panels(&workspace, cx).remove(0);
    close(&panel, cx);
    assert!(panels(&workspace, cx).is_empty(), "nothing is lost");
}

fn ask_for_column(cx: &mut VisualTestContext) {
    menu_of(("diagram-card", 1_usize), cx);
    press("new-column", cx);
}

#[gpui_kit::test]
fn a_cancelled_column_runs_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(shop(), cx);
    ask_for_column(cx);
    assert_eq!(
        label("column-script", cx).as_deref(),
        Some("alter table s.orders add column column_name integer;")
    );
    press("column-cancel", cx);
    assert_eq!(
        label("pending-question", cx).as_deref(),
        Some("Discard pending changes?")
    );
    press("pending-cancel", cx);
    assert!(label("column-script", cx).is_some(), "it goes on");

    cx.simulate_keystrokes("escape");
    press("pending-discard", cx);
    assert!(!dialog_open(cx));
    assert!(script(&mut commands).is_none());
}

#[gpui_kit::test]
fn an_added_column_reads_its_card_again(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(shop(), cx);
    drag(1, (0., 150.), cx);
    let moved = card(1, cx).expect("the card is drawn");
    ask_for_column(cx);
    type_text("total", cx);
    press("column-apply", cx);
    let (sent, reply) = script(&mut commands).expect("it runs");
    assert_eq!(sent, "alter table s.orders add column total integer;");
    let refused = CoreError::ObjectNotFound("table s.orders".into());
    let why = refused.to_string();
    reply.send(Err(refused)).expect("the dialog waits");
    assert_eq!(label("column-error", cx), Some(why));

    press("column-apply", cx);
    let (_, reply) = script(&mut commands).expect("it runs again");
    reply.send(Ok(())).expect("the dialog waits");
    assert!(!dialog_open(cx));

    let (mut read, mut listed) = (None, false);
    while let Ok(command) = commands.try_recv() {
        match command {
            Command::Browse(BrowseCommand::DiagramTable(schema, table, reply)) => {
                assert_eq!((schema.as_str(), table.as_str()), ("s", "orders"));
                read = Some(reply);
            }
            Command::Browse(BrowseCommand::Schema(schema, _)) => listed |= schema == "s",
            _ => {}
        }
    }
    assert!(listed, "the explorer lists the schema again");
    let mut orders = table("orders", &["customers"]);
    let mut total = orders.details.columns[0].clone();
    total.name = "total".to_owned();
    orders.details.columns.push(total);
    let read = read.expect("the card is read again");
    assert!(read.send(Ok(orders)).is_ok(), "the tab waits");
    assert!(label("total", cx).is_some());
    let after = card(1, cx).expect("the card is drawn");
    assert_eq!(after.origin, moved.origin);
}

#[test]
fn a_new_note_goes_to_the_nearest_free_cell() {
    // The cards are at (0, 0), (1, 0) and (0, 1).
    for (near, expected) in [
        (cell(1, 1), cell(1, 1)),
        (cell(1, 0), cell(2, 0)),
        (cell(0, 0), cell(2, 0)),
        (cell(7, 9), cell(7, 9)),
    ] {
        assert_eq!(free_cell(&shop(), near), expected, "{near:?}");
    }
}
