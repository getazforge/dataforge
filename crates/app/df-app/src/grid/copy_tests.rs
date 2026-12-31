//! Copying the selection of a table grid and of a console's result grid.

use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::component::Root;
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, ClipboardItem, Entity, Focusable, Modifiers, MouseButton, TestAppContext,
    VisualTestContext, point, px,
};

use super::GridPanel;
use super::tests::{click, enter, table_named};
use crate::backend::{Backend, BrowseCommand, Command, Edited, Page};

pub(super) fn rows() -> RowSet {
    let column = |name: &str, type_name: &str| Column {
        name: name.into(),
        type_name: type_name.into(),
    };
    let row = |id: &str, name: Option<&str>| vec![Some(id.to_owned()), name.map(str::to_owned)];
    RowSet {
        columns: vec![column("id", "int4"), column("name", "text")],
        rows: vec![row("1", Some("say \"hi\", ñ")), row("2", None)],
        has_more: false,
    }
}

fn page() -> Page {
    let set = rows();
    df_core::grid::Window {
        columns: set.columns,
        rows: set.rows,
        first_row: 0,
        has_more: false,
    }
    .into()
}

pub(super) fn build(
    backend: Backend,
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let mut panel = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| GridPanel::new(backend, window, cx));
        panel = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    (panel.expect("the window builds its view"), cx)
}

/// A table grid holding [`rows`].
pub(super) fn table(
    cx: &mut TestAppContext,
) -> (
    Entity<GridPanel>,
    tokio::sync::mpsc::UnboundedReceiver<Command>,
    &mut VisualTestContext,
) {
    table_of(Engine::Postgres, cx)
}

pub(super) fn table_of(
    engine: Engine,
    cx: &mut TestAppContext,
) -> (
    Entity<GridPanel>,
    tokio::sync::mpsc::UnboundedReceiver<Command>,
    &mut VisualTestContext,
) {
    let (backend, mut received) = Backend::fake_on(engine);
    let (panel, cx) = build(backend, cx);
    panel.update(cx, |panel, cx| panel.open_table(table_named("t"), cx));
    let Ok(Command::Browse(BrowseCommand::OpenTable(_, _, reply))) = received.try_recv() else {
        panic!("expected the table to be opened");
    };
    reply.send(Ok(page())).expect("the grid waits");
    cx.run_until_parked();
    let related = received.try_recv();
    assert!(matches!(
        related,
        Ok(Command::Browse(BrowseCommand::Referencing(..)))
    ));
    (panel, received, cx)
}

/// Selects in the grid and focuses it, with something else on the clipboard.
pub(super) fn select(
    panel: &Entity<GridPanel>,
    selection: TableSelection,
    cx: &mut VisualTestContext,
) {
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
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

/// The clipboard's text; an item holding an empty string reports none.
pub(super) fn clipboard(cx: &mut VisualTestContext) -> String {
    let item = cx.read_from_clipboard().expect("an item on the clipboard");
    item.text().unwrap_or_default()
}

pub(super) fn copy(cx: &mut VisualTestContext) -> String {
    cx.simulate_keystrokes("secondary-c");
    cx.run_until_parked();
    clipboard(cx)
}

/// Right-clicks the element and picks the menu's `item`th entry.
pub(super) fn pick(element: &'static str, item: usize, cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(element, cx);
    });
    cx.run_until_parked();
    for _ in 0..=item {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    clipboard(cx)
}

#[gpui_kit::test]
fn a_cell_copies_its_value_alone(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);

    select(&panel, TableSelection::Cell(0, 1), cx);
    assert_eq!(copy(cx), "say \"hi\", ñ");
    select(&panel, TableSelection::Cell(1, 1), cx);
    assert_eq!(copy(cx), "");
}

#[gpui_kit::test]
fn a_row_copies_as_tsv_with_the_header(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);

    select(&panel, TableSelection::Row(0), cx);
    assert_eq!(copy(cx), "id\tname\n1\t\"say \"\"hi\"\", ñ\"\n");
}

#[gpui_kit::test]
fn nothing_selected_copies_nothing(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);

    select(&panel, TableSelection::None, cx);
    assert_eq!(copy(cx), "before");
}

#[gpui_kit::test]
fn the_menu_of_a_cell_copies_its_row_in_each_format(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    assert_eq!(pick("cell-1-1", 0, cx), "id\tname\n2\t\n");
    assert_eq!(pick("cell-1-1", 1, cx), "id,name\n2,\n");
    assert_eq!(
        pick("cell-1-0", 4, cx),
        "[\n  {\n    \"id\": 2,\n    \"name\": null\n  }\n]\n"
    );
}

#[gpui_kit::test]
fn a_pending_edit_is_copied_with_its_new_value(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = table(cx);
    select(&panel, TableSelection::Cell(1, 1), cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("amy");
    enter(cx);
    let Ok(Command::Browse(BrowseCommand::EditCell(_, reply))) = commands.try_recv() else {
        panic!("expected an edit");
    };
    reply.send(Ok(Edited::Staged(1))).expect("the grid waits");
    cx.run_until_parked();

    select(&panel, TableSelection::Cell(1, 1), cx);
    assert_eq!(copy(cx), "amy");
    select(&panel, TableSelection::Row(1), cx);
    assert_eq!(copy(cx), "id\tname\n2\tamy\n");
    assert_eq!(
        pick("cell-1-0", 5, cx),
        "| id | name |\n| --- | --- |\n| 2 | amy |\n"
    );
    assert_eq!(
        pick("cell-1-0", 6, cx),
        "insert into s.t (id, name) values ('2', 'amy');\n"
    );
}

#[gpui_kit::test]
fn a_table_row_copies_as_markdown_and_as_an_insert_into_its_table(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    assert_eq!(
        pick("cell-0-0", 5, cx),
        "| id | name |\n| --- | --- |\n| 1 | say \"hi\", ñ |\n"
    );
    assert_eq!(
        pick("cell-1-0", 6, cx),
        "insert into s.t (id, name) values ('2', null);\n"
    );
}

#[gpui_kit::test]
fn an_insert_is_written_for_the_grids_engine(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table_of(Engine::SqlServer, cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    assert_eq!(
        pick("cell-0-0", 6, cx),
        "insert into [s].[t] ([id], [name]) values (N'1', N'say \"hi\", ñ');\n"
    );
}

#[gpui_kit::test]
fn a_result_grid_copies_like_a_table_grid(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    panel.update(cx, |panel, cx| panel.show_result(&rows(), cx));
    cx.run_until_parked();

    select(&panel, TableSelection::Cell(0, 0), cx);
    assert_eq!(copy(cx), "1");
    select(&panel, TableSelection::Row(1), cx);
    assert_eq!(copy(cx), "id\tname\n2\t\n");
    assert_eq!(
        pick("cell-0-0", 1, cx),
        "id,name\n1,\"say \"\"hi\"\", ñ\"\n"
    );
    assert_eq!(
        pick("cell-1-0", 5, cx),
        "| id | name |\n| --- | --- |\n| 2 |  |\n"
    );
    assert_eq!(
        pick("cell-1-0", 6, cx),
        "insert into my_table (id, name) values ('2', null);\n"
    );
}

#[gpui_kit::test]
fn clicks_select_a_cell_and_the_margin_selects_its_row(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    select(&panel, TableSelection::None, cx);

    click("cell-0-0", cx);
    assert_eq!(copy(cx), "1");
    // The margin has no id to find: it ends where the padding of the first cell begins.
    let first = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("cell-1-0").bounds()
    });
    let margin = point(first.left() - px(14.), first.center().y);
    cx.simulate_click(margin, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(copy(cx), "id\tname\n2\t\n");

    // The margin opens the table's own row menu.
    cx.simulate_mouse_down(margin, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(margin, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    assert_eq!(clipboard(cx), "id,name\n2,\n");
}
