//! Editing cells of an open table against the fake backend.

use df_core::CoreError;
use df_core::grid::{Value, Window as RowWindow};
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::component::Root;
use gpui_kit::component::table::TableDelegate;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext};
use tokio::sync::oneshot::Sender;

use super::GridPanel;
use super::editor::Field;
use super::tests::{Commands, click, enter, label, sent, shown, table_named};
use crate::backend::{Backend, BrowseCommand, CellEdit, Edited, Page, Submitted};

pub(super) type Reply<T> = Sender<Result<T, CoreError>>;

/// Rows of `(name, mood)`, where `mood` only accepts `sad` and `ok`.
pub(super) fn page(edits: &[(usize, usize, &str)], pending: usize) -> Page {
    let column = |name: &str| Column {
        name: name.into(),
        type_name: "text".into(),
    };
    let row = |name: &str, mood: &str| vec![Some(name.to_owned()), Some(mood.to_owned())];
    Page {
        window: RowWindow {
            columns: vec![column("name"), column("mood")],
            rows: vec![row("ann", "sad"), row("bob", "ok")],
            first_row: 0,
            has_more: false,
        },
        pending,
        edits: edits
            .iter()
            .map(|(row, column, value)| (*row, *column, Some((*value).to_owned()).into()))
            .collect(),
        deleted: Vec::new(),
        inserted: Vec::new(),
        allowed: vec![None, Some(vec!["sad".into(), "ok".into()])],
        key: vec!["name".into()],
        related: Vec::new(),
    }
}

pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    open_on(Engine::Postgres, page(&[], 0), cx)
}

/// A grid of an `engine` table whose first page is `first`.
pub(super) fn open_on(
    engine: Engine,
    first: Page,
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (backend, received) = Backend::fake_on(engine);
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
    reply.send(Ok(first)).expect("the grid waits");
    cx.run_until_parked();
    (panel, commands, cx)
}

pub(super) fn select(
    panel: &Entity<GridPanel>,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        let table = panel.read(cx).table.clone();
        table.update(cx, |state, cx| {
            state.set_selected_cell(row, column, cx);
            state.focus_handle(cx).focus(window, cx);
        });
        window.refresh();
    });
    cx.run_until_parked();
}

pub(super) fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

pub(super) fn cell(
    panel: &Entity<GridPanel>,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> String {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        panel.table.read(cx).delegate().cell_text(row, column, cx)
    })
}

/// What the text editor holds, if it is open.
pub(super) fn editing(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let editor = panel.table.read(cx).delegate().editor.as_ref()?;
        match editor.field() {
            Field::Text(input) => Some(input.read(cx).value().to_string()),
            Field::Nested(input) => Some(input.read(cx).value().to_string()),
            Field::Labels(..) => None,
        }
    })
}

/// How many labels the open list offers.
fn listed(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Option<usize> {
    assert!(shown("grid-editor", cx));
    panel.read_with(cx, |panel, cx| {
        let editor = panel.table.read(cx).delegate().editor.as_ref()?;
        match editor.field() {
            Field::Labels(state, ..) => Some(state.read(cx).matched_count()),
            Field::Text(_) | Field::Nested(_) => None,
        }
    })
}

pub(super) fn staged(commands: &mut Commands) -> (CellEdit, Reply<Edited>) {
    let BrowseCommand::EditCell(edit, reply) = sent(commands) else {
        panic!("expected an edit");
    };
    (edit, reply)
}

pub(super) fn submitted(commands: &mut Commands) -> Reply<Submitted> {
    let BrowseCommand::Submit(_, reply) = sent(commands) else {
        panic!("expected a submit");
    };
    reply
}

/// Edits the selected cell to `value` and accepts it as the `pending`th change.
pub(super) fn change(
    value: &str,
    pending: usize,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    press("enter", cx);
    cx.simulate_input(value);
    enter(cx);
    let (_, reply) = staged(commands);
    reply.send(Ok(Edited::Staged(pending))).expect("waits");
    cx.run_until_parked();
}

pub(super) fn value(text: &str) -> Value {
    Some(text.to_owned())
}

#[gpui_kit::test]
fn enter_edits_the_old_value_and_marks_the_cell(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);

    press("enter", cx);
    assert_eq!(editing(&panel, cx).as_deref(), Some("ann"));
    // The old value is selected, so typing replaces it.
    cx.simulate_input("amy");
    assert_eq!(editing(&panel, cx).as_deref(), Some("amy"));
    enter(cx);

    let (edit, reply) = staged(&mut commands);
    assert_eq!((edit.row, edit.column.as_str()), (0, "name"));
    assert_eq!(edit.value, value("amy").into());
    assert_eq!(edit.shown, [value("ann"), value("sad")]);
    assert_eq!(editing(&panel, cx), None);
    reply.send(Ok(Edited::Staged(1))).expect("waits");

    assert_eq!(cell(&panel, 0, 0, cx), "amy");
    assert!(shown("pending-0-0", cx));
    assert!(!shown("pending-1-0", cx));
    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
}

#[gpui_kit::test]
fn escape_leaves_the_cell_unchanged(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);

    press("f2", cx);
    cx.simulate_input("amy");
    press("escape", cx);

    assert_eq!(editing(&panel, cx), None);
    assert!(commands.next().is_none());
    assert_eq!(cell(&panel, 0, 0, cx), "ann");
    assert!(!shown("grid-pending", cx));
}

#[gpui_kit::test]
fn an_untouched_value_is_not_a_change(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);

    press("enter", cx);
    enter(cx);

    assert_eq!(editing(&panel, cx), None);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn typing_on_a_cell_starts_a_new_value(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);

    cx.simulate_input("zed");
    assert_eq!(editing(&panel, cx).as_deref(), Some("zed"));
    enter(cx);

    assert_eq!(staged(&mut commands).0.value, value("zed").into());
}

#[gpui_kit::test]
fn tab_commits_and_selects_the_next_cell(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);

    cx.simulate_input("amy");
    press("tab", cx);

    assert_eq!(staged(&mut commands).0.value, value("amy").into());
    let selected = panel.read_with(cx, |panel, cx| panel.table.read(cx).selected_cell());
    assert_eq!(selected, Some((0, 1)));
}

#[gpui_kit::test]
fn leaving_the_editor_commits_what_was_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    cx.simulate_input("amy");

    click("grid-where", cx);

    assert_eq!(editing(&panel, cx), None);
    assert_eq!(staged(&mut commands).0.value, value("amy").into());
}

#[gpui_kit::test]
fn a_shortcut_sets_the_cell_to_null(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 1, 0, cx);

    press("secondary-alt-n", cx);

    let (edit, reply) = staged(&mut commands);
    assert_eq!((edit.row, edit.value), (1, None.into()));
    reply.send(Ok(Edited::Staged(1))).expect("waits");
    assert_eq!(cell(&panel, 1, 0, cx), "NULL");
    assert!(shown("pending-1-0", cx));
}

#[gpui_kit::test]
fn an_enum_column_lists_only_its_labels(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 1, cx);

    press("enter", cx);
    assert_eq!(listed(&panel, cx), Some(2));
    // The list starts on the current label, `sad`.
    press("down", cx);
    enter(cx);

    let (edit, _reply) = staged(&mut commands);
    assert_eq!(
        (edit.column.as_str(), edit.value),
        ("mood", value("ok").into())
    );
    assert!(!shown("grid-editor", cx));
}

#[gpui_kit::test]
fn typing_searches_the_labels_and_nothing_else_can_be_entered(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 1, cx);

    cx.simulate_input("glad");
    assert_eq!(listed(&panel, cx), Some(0));
    enter(cx);

    assert!(commands.next().is_none());
    assert_eq!(cell(&panel, 0, 1, cx), "sad");
}

#[gpui_kit::test]
fn a_refused_value_shows_why_and_leaves_the_cell(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    cx.simulate_input("amy");
    enter(cx);

    let (_, reply) = staged(&mut commands);
    let refused = CoreError::UnknownColumn("name".into());
    let message = refused.to_string();
    reply.send(Err(refused)).expect("waits");

    assert_eq!(label("grid-status", cx), Some(message));
    assert_eq!(cell(&panel, 0, 0, cx), "ann");
    assert!(!shown("pending-0-0", cx));
    assert!(!shown("grid-pending", cx));
}

#[gpui_kit::test]
fn a_row_that_changed_on_the_server_is_shown_instead_of_edited(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    cx.simulate_input("amy");
    enter(cx);

    let (_, reply) = staged(&mut commands);
    let mut fresh = page(&[], 0);
    fresh.window.rows[0][0] = value("eve");
    reply
        .send(Ok(Edited::Moved(Box::new(fresh))))
        .expect("waits");

    assert_eq!(cell(&panel, 0, 0, cx), "eve");
    assert_eq!(
        label("grid-status", cx).as_deref(),
        Some("The row changed on the server")
    );
}

#[gpui_kit::test]
fn a_consoles_result_cannot_be_edited(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let result = RowSet {
        columns: page(&[], 0).window.columns,
        rows: page(&[], 0).window.rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    select(&panel, 0, 0, cx);

    press("enter", cx);
    cx.simulate_input("x");
    press("secondary-alt-n", cx);

    assert!(!shown("grid-editor", cx));
    assert!(commands.next().is_none());
}
