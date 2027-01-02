//! Adding, deleting, reverting and previewing rows of an open table against the fake
//! backend.

use df_core::CoreError;
use df_core::grid::{Dml, Staged, Value, Window as RowWindow};
use df_driver_api::{Column, Param};
use gpui_kit::component::Root;
use gpui_kit::component::table::{TableDelegate, TableSelection};
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext};
use tokio::sync::oneshot::Sender;

use super::GridPanel;
use super::tests::{Commands, click, enter, label, sent, shown, table_named};
use crate::backend::{Backend, BrowseCommand, Changed, NewRow, Page, Staging, Submitted};

/// The rows `ann` and `bob` of `(name, mood)`, with what is pending about them.
pub(super) fn page(pending: usize, deleted: &[usize], inserted: Vec<NewRow>) -> Page {
    let column = |name: &str| Column {
        name: name.into(),
        type_name: "text".into(),
    };
    let row = |name: &str, mood: &str| vec![Some(name.to_owned()), Some(mood.to_owned())];
    let mut page = Page::from(RowWindow {
        columns: vec![column("name"), column("mood")],
        rows: vec![row("ann", "sad"), row("bob", "ok")],
        first_row: 0,
        has_more: false,
    });
    page.pending = pending;
    page.deleted = deleted.to_vec();
    page.inserted = inserted;
    page
}

pub(super) fn typed(column: &str, value: &str) -> NewRow {
    vec![(column.to_owned(), Some(value.to_owned()).into())]
}

pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (backend, received) = Backend::fake();
    let mut commands = Commands {
        received,
        pages: Vec::new(),
        referencing: Vec::new(),
    };
    cx.update(gpui_kit::init);
    let mut panel = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| GridPanel::new(backend, window, cx));
        panel = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    let panel = panel.expect("the window builds its view");
    panel.update(cx, |panel, cx| panel.open_table(table_named("t"), cx));
    let BrowseCommand::OpenTable(_, _, reply) = sent(&mut commands) else {
        panic!("expected the table to be opened");
    };
    reply
        .send(Ok(page(0, &[], Vec::new())))
        .expect("the grid waits");
    cx.run_until_parked();
    (panel, commands, cx)
}

pub(super) fn select(
    panel: &Entity<GridPanel>,
    selection: TableSelection,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        let table = panel.read(cx).table.clone();
        table.update(cx, |state, cx| {
            state.set_selection(selection, cx);
            state.focus_handle(cx).focus(window, cx);
        });
        window.refresh();
    });
    cx.run_until_parked();
}

pub(super) fn selected(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> TableSelection {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| panel.table.read(cx).selection())
}

/// The cells of the grid, row by row.
pub(super) fn cells(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Vec<[String; 2]> {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let delegate = panel.table.read(cx).delegate();
        (0..delegate.rows_count(cx))
            .map(|row| [0, 1].map(|column| delegate.cell_text(row, column, cx)))
            .collect()
    })
}

pub(super) fn staged(commands: &mut Commands) -> (Staging, Sender<Result<Changed, CoreError>>) {
    let BrowseCommand::Stage(staging, reply) = sent(commands) else {
        panic!("expected a change of the pending rows");
    };
    (staging, reply)
}

pub(super) fn answer(
    reply: Sender<Result<Changed, CoreError>>,
    page: Page,
    cx: &mut VisualTestContext,
) {
    reply.send(Ok(Changed::Done(page))).expect("the grid waits");
    cx.run_until_parked();
}

/// Adds a row to the two on the server.
pub(super) fn add_row(commands: &mut Commands, cx: &mut VisualTestContext) {
    click("add-row", cx);
    let (staging, reply) = staged(commands);
    assert!(matches!(staging, Staging::AddRow), "{staging:?}");
    answer(reply, page(1, &[], vec![Vec::new()]), cx);
}

pub(super) fn value(text: &str) -> Value {
    Some(text.to_owned())
}

#[gpui_kit::test]
fn a_new_row_comes_last_and_takes_what_is_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    add_row(&mut commands, cx);

    assert_eq!(cells(&panel, cx)[2], ["DEFAULT", "DEFAULT"]);
    assert_eq!(selected(&panel, cx), TableSelection::Cell(2, 0));
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));

    cx.simulate_input("cat");
    enter(cx);
    let (staging, reply) = staged(&mut commands);
    let Staging::SetNew {
        row,
        column,
        value: set,
    } = staging
    else {
        panic!("expected a value of the new row, got {staging:?}");
    };
    assert_eq!(
        (row, column.as_str(), set),
        (0, "name", value("cat").into())
    );
    answer(reply, page(1, &[], vec![typed("name", "cat")]), cx);

    assert_eq!(cells(&panel, cx)[2], ["cat", "DEFAULT"]);
}

#[gpui_kit::test]
fn null_on_an_untouched_column_of_a_new_row_is_sent(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);

    cx.simulate_keystrokes("secondary-alt-n");
    cx.run_until_parked();

    let (staging, _reply) = staged(&mut commands);
    assert!(
        matches!(
            staging,
            Staging::SetNew {
                value: Staged::Value(None),
                ..
            }
        ),
        "{staging:?}"
    );
}

#[gpui_kit::test]
fn a_deleted_row_stays_marked_and_cannot_be_edited(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(1, 0), cx);

    click("delete-row", cx);
    let (staging, reply) = staged(&mut commands);
    let Staging::Delete(at) = staging else {
        panic!("expected a deletion, got {staging:?}");
    };
    assert_eq!((at.row, at.shown), (1, vec![value("bob"), value("ok")]));
    answer(reply, page(1, &[1], Vec::new()), cx);

    assert_eq!(cells(&panel, cx)[1], ["bob", "ok"]);
    assert!(shown("deleted-1-0", cx));
    assert!(!shown("deleted-0-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!shown("grid-editor", cx));
    // Deleting it again asks nothing.
    click("delete-row", cx);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn deleting_waits_for_the_value_being_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);
    cx.simulate_input("amy");

    click("delete-row", cx);
    let BrowseCommand::EditCell(_, reply) = sent(&mut commands) else {
        panic!("expected the edit first");
    };
    assert!(commands.next().is_none());
    reply
        .send(Ok(crate::backend::Edited::Staged(1)))
        .expect("waits");
    cx.run_until_parked();

    let (staging, _reply) = staged(&mut commands);
    assert!(matches!(staging, Staging::Delete(_)), "{staging:?}");
}

#[gpui_kit::test]
fn revert_selected_drops_one_change_and_keeps_the_others(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    select(&panel, TableSelection::Row(1), cx);
    click("delete-row", cx);
    let (_, reply) = staged(&mut commands);
    answer(reply, page(2, &[1], vec![Vec::new()]), cx);

    // A row without a change has nothing to revert.
    select(&panel, TableSelection::Row(0), cx);
    click("revert-selected", cx);
    assert!(commands.next().is_none());

    select(&panel, TableSelection::Cell(1, 1), cx);
    click("revert-selected", cx);
    let (staging, reply) = staged(&mut commands);
    let Staging::Revert { at, column } = staging else {
        panic!("expected a revert, got {staging:?}");
    };
    assert_eq!((at.row, column), (1, None));
    answer(reply, page(1, &[], vec![Vec::new()]), cx);

    assert!(!shown("deleted-1-0", cx));
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));

    select(&panel, TableSelection::Cell(2, 0), cx);
    click("revert-selected", cx);
    let (staging, reply) = staged(&mut commands);
    assert!(matches!(staging, Staging::DropNew(0)), "{staging:?}");
    answer(reply, page(0, &[], Vec::new()), cx);

    assert_eq!(cells(&panel, cx).len(), 2);
    assert_eq!(selected(&panel, cx), TableSelection::None);
    assert!(!shown("grid-pending", cx));
}

fn statements() -> Vec<Dml> {
    let text = |value: &str| Some(Param::Text(value.to_owned()));
    vec![
        Dml {
            sql: r#"delete from "s"."t" where "name" = $1"#.into(),
            params: vec![text("o'hara")],
        },
        Dml {
            sql: r#"insert into "s"."t" ("name", "mood") values ($1, $2)"#.into(),
            params: vec![Some(Param::Bytes(vec![10, 255])), None],
        },
    ]
}

fn preview(commands: &mut Commands, cx: &mut VisualTestContext) {
    click("preview-changes", cx);
    let BrowseCommand::Preview(reply) = sent(commands) else {
        panic!("expected a preview");
    };
    reply.send(Ok(statements())).expect("the grid waits");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn preview_lists_each_statement_with_its_values(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);

    preview(&mut commands, cx);

    assert_eq!(
        label("statement-0", cx).as_deref(),
        Some("delete from \"s\".\"t\" where \"name\" = $1\n-- 'o''hara'")
    );
    assert_eq!(
        label("statement-1", cx).as_deref(),
        Some("insert into \"s\".\"t\" (\"name\", \"mood\") values ($1, $2)\n-- 0x0AFF, NULL")
    );
    click("preview-cancel", cx);
    assert!(!shown("statement-0", cx));
    assert!(commands.next().is_none());
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}

#[gpui_kit::test]
fn a_failed_submit_from_the_preview_keeps_the_changes(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    preview(&mut commands, cx);

    click("preview-submit", cx);
    assert!(!shown("statement-0", cx));
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };
    let error = CoreError::UnexpectedResult("violates not-null constraint".into());
    reply.send(Err(error)).expect("waits");

    let status = label("grid-status", cx).expect("a status line");
    assert!(status.contains("violates not-null constraint"), "{status}");
    assert!(shown("new-2-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));

    click("submit-changes", cx);
    let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
        panic!("expected a submit");
    };
    let reloaded = Submitted::Reloaded(page(0, &[], Vec::new()));
    reply.send(Ok(reloaded)).expect("waits");

    assert_eq!(cells(&panel, cx).len(), 2);
    assert!(!shown("grid-pending", cx));
}

#[gpui_kit::test]
fn a_selected_new_row_stays_last_and_selected_when_a_page_arrives(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);

    // What scrolling asks for once the new row is out of view.
    panel.update(cx, |panel, cx| {
        panel.table.update(cx, |state, cx| {
            state.delegate_mut().fetch(3, cx);
        });
    });
    assert!(commands.next().is_none());
    let Some(BrowseCommand::GotoRow(3, reply)) = commands.pages.pop() else {
        panic!("expected the next page to be asked for");
    };
    let mut next = page(1, &[], vec![Vec::new()]);
    next.window.first_row = 2;
    reply.send(Ok(next)).expect("waits");

    assert_eq!(selected(&panel, cx), TableSelection::Cell(4, 0));
    assert_eq!(cells(&panel, cx)[4], ["DEFAULT", "DEFAULT"]);
}
