//! The row commands in the window: their shortcuts, the palette and the main menu act
//! on the grid that has the focus and leave the console's keys to the console.

use df_core::grid::Window as RowWindow;
use df_core::keymap::Action;
use df_driver_api::Column;
use gpui_kit::component::WindowExt;
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Role, TestAppContext, VisualTestContext};

use super::GridPanel;
use crate::backend::{BrowseCommand, Command, Page, Staging};
use crate::explorer::tests::{Commands, SEP, browse, click};
use crate::main_menu::tests::{choose, open_menu};
use crate::main_menu::tests_edit::{clipboard, offered};
use crate::palette::tests::{chord, command_enabled, keys, open as open_window, run_command};
use crate::workspace::Workspace;
use crate::workspace::tests::write;

const ROW_COMMANDS: [&str; 6] = [
    "Add row",
    "Clone row",
    "Delete rows",
    "Revert selected",
    "Preview pending changes",
    "Submit",
];

/// The rows `1` and `2` of `(id)`, the first marked for deletion, so that there is
/// something to revert and to submit.
fn page() -> Page {
    let mut page = Page::from(RowWindow {
        columns: vec![Column {
            name: "id".into(),
            type_name: "int4".into(),
        }],
        rows: vec![vec![Some("1".into())], vec![Some("2".into())]],
        first_row: 0,
        has_more: false,
    });
    page.pending = 1;
    page.deleted = vec![0];
    page
}

fn click_table(name: &str, cx: &mut VisualTestContext) {
    click(format!("0{SEP}t{SEP}sales{SEP}{name}").into(), cx);
}

/// A window showing `sales.orders` with a pending change.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, mut commands, cx) = open_window(cx);
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    click_table("orders", cx);
    let BrowseCommand::OpenTable(_, _, reply) = browse(&mut commands) else {
        panic!("expected the table to be opened");
    };
    reply.send(Ok(page())).expect("the grid waits");
    cx.run_until_parked();
    (workspace, commands, cx)
}

fn grid(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<GridPanel> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.output().read(cx).grid().clone()
    })
}

/// Selects the first cell of the grid and gives it the focus.
fn focus_grid(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let table = grid(workspace, cx).read_with(cx, |grid, _| grid.table.clone());
    cx.update(|window, cx| {
        table.update(cx, |state, cx| {
            state.set_selection(TableSelection::Cell(0, 0), cx);
            state.focus_handle(cx).focus(window, cx);
        });
        window.refresh();
    });
    cx.run_until_parked();
}

fn focus_console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    write(workspace, "select 1", cx);
}

/// What the grid asked the core for, skipping what it reads by itself and the consoles' commands.
fn asked(commands: &mut Commands) -> Option<BrowseCommand> {
    loop {
        match commands.try_recv().ok()? {
            Command::Browse(
                BrowseCommand::GotoRow(..)
                | BrowseCommand::Referencing(..)
                | BrowseCommand::Complete(_),
            )
            | Command::Query(_)
            | Command::Take(_)
            | Command::EndSessions => {}
            Command::Browse(command) => return Some(command),
        }
    }
}

fn staging(commands: &mut Commands) -> Staging {
    let Some(BrowseCommand::Stage(staging, _)) = asked(commands) else {
        panic!("expected a change of the pending rows");
    };
    staging
}

/// Whether `keystrokes` pressed in the grid ask the core for what `expected` accepts.
/// Each press has its own window, as a command unanswered holds back the next.
fn reaches(keystrokes: &str, expected: impl Fn(BrowseCommand) -> bool, cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_grid(&workspace, cx);

    keys(keystrokes, cx);

    let command = asked(&mut commands).expect("the grid sent a command");
    assert!(expected(command), "{keystrokes}");
}

#[gpui_kit::test]
fn alt_insert_in_the_grid_adds_a_row(cx: &mut TestAppContext) {
    let added = |command| matches!(command, BrowseCommand::Stage(Staging::AddRow, _));
    reaches(&chord(Action::AddRow), added, cx);
}

#[gpui_kit::test]
fn ctrl_d_in_the_grid_clones_the_row(cx: &mut TestAppContext) {
    let cloned = |command| matches!(command, BrowseCommand::Stage(Staging::Clone(_), _));
    reaches(&chord(Action::CloneRow), cloned, cx);
}

#[gpui_kit::test]
fn ctrl_y_in_the_grid_deletes_the_row(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_grid(&workspace, cx);
    // The first row waits for its deletion already.
    keys("down", cx);

    keys(&chord(Action::DeleteRows), cx);

    assert!(matches!(staging(&mut commands), Staging::Delete(at) if at.row == 1));
}

#[gpui_kit::test]
fn ctrl_alt_z_in_the_grid_reverts_the_selected_change(cx: &mut TestAppContext) {
    let reverted = |command| matches!(command, BrowseCommand::Stage(Staging::Revert { .. }, _));
    reaches(&chord(Action::RevertSelected), reverted, cx);
}

#[gpui_kit::test]
fn ctrl_enter_in_the_grid_submits(cx: &mut TestAppContext) {
    let submitted = |command| matches!(command, BrowseCommand::Submit(..));
    reaches(&chord(Action::Submit), submitted, cx);
}

#[gpui_kit::test]
fn the_grids_keys_stay_the_consoles_in_the_console(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_console(&workspace, cx);

    for action in [Action::AddRow, Action::DeleteRows, Action::RevertSelected] {
        keys(&chord(action), cx);
    }
    keys(&chord(Action::CloneRow), cx);
    assert!(asked(&mut commands).is_none());
    let text = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let editor = console.expect("a console").read(cx).editor();
        editor.read(cx).value().to_string()
    });
    assert_eq!(text, "select 1\nselect 1", "Ctrl+D duplicates the line");

    keys(&chord(Action::Submit), cx);
    assert!(asked(&mut commands).is_none(), "Ctrl+Enter does not submit");
}

#[gpui_kit::test]
fn the_palette_runs_the_row_commands_on_the_focused_grid(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_grid(&workspace, cx);
    for title in ROW_COMMANDS {
        assert!(command_enabled(title, cx), "{title}");
    }

    run_command("Clone row", cx);

    assert!(matches!(staging(&mut commands), Staging::Clone(_)));
}

#[gpui_kit::test]
fn the_row_commands_are_disabled_outside_the_grid(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    focus_console(&workspace, cx);

    for title in ROW_COMMANDS {
        assert!(!command_enabled(title, cx), "{title}");
    }
}

/// Opens the Edit menu and returns whether the item titled `title` can be chosen.
fn menu_enabled(title: &str, cx: &mut VisualTestContext) -> bool {
    open_menu("Edit", cx);
    let enabled = cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        let item = items.iter().find(|item| item.label() == Some(title));
        item.expect("the item is in the menu").disabled() != Some(true)
    });
    keys("escape", cx);
    enabled
}

#[gpui_kit::test]
fn the_menu_runs_the_row_commands_on_the_focused_grid(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_console(&workspace, cx);
    assert!(!menu_enabled("Add row", cx));

    focus_grid(&workspace, cx);
    assert!(menu_enabled("Add row", cx));
    open_menu("Edit", cx);
    cx.update(|window, cx| window.render_frame(cx));
    click("add_row".into(), cx);
    cx.run_until_parked();

    assert!(matches!(staging(&mut commands), Staging::AddRow));
}

#[gpui_kit::test]
fn the_edit_items_act_on_the_focused_grid(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_grid(&workspace, cx);
    // The first row waits for its deletion: its cell is there to copy, not to empty.
    assert_eq!(offered(cx), ["Copy", "Paste"]);
    choose("Edit", "copy", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("1"));

    keys("down", cx);
    assert_eq!(offered(cx), ["Cut", "Copy", "Paste"]);
    choose("Edit", "cut", cx);
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("2"));
    let Some(BrowseCommand::EditCell(edit, _)) = asked(&mut commands) else {
        panic!("expected an edit of the cell");
    };
    assert_eq!(
        (edit.row, edit.column.as_str(), edit.value),
        (1, "id", None.into())
    );
}

#[gpui_kit::test]
fn ctrl_x_in_the_grid_cuts_the_cell(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_grid(&workspace, cx);
    keys("secondary-x", cx);
    assert!(asked(&mut commands).is_none(), "its row is deleted");

    keys("down secondary-x", cx);

    assert_eq!(clipboard(cx).as_deref(), Some("2"));
    assert!(matches!(
        asked(&mut commands),
        Some(BrowseCommand::EditCell(edit, _)) if edit.value.value().is_none()
    ));
}

#[gpui_kit::test]
fn the_grid_offers_to_cut_one_cell_and_nothing_without_a_selection(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    focus_grid(&workspace, cx);
    keys("shift-down", cx);
    assert_eq!(offered(cx), ["Copy", "Paste"], "a range");

    let table = grid(&workspace, cx).read_with(cx, |grid, _| grid.table.clone());
    focus_grid(&workspace, cx);
    keys("down enter", cx);
    assert!(table.read_with(cx, |state, _| state.delegate().editor.is_some()));
    // It closes as the menu opens.
    assert!(offered(cx).is_empty(), "a cell's editor");

    focus_grid(&workspace, cx);
    table.update(cx, |state, cx| state.clear_selection(cx));
    assert!(offered(cx).is_empty(), "nothing selected");
}

#[gpui_kit::test]
fn another_table_from_the_explorer_asks_before_dropping_changes(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    focus_console(&workspace, cx);

    click_table("customers", cx);

    assert!(asked(&mut commands).is_none());
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    let shown = workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx);
        (
            output.table_selected(),
            output.grid().read(cx).table_name(cx),
        )
    });
    // The changes asked about are on screen.
    assert_eq!(shown, (true, Some("sales.orders".into())));
}

#[gpui_kit::test]
fn quitting_asks_before_dropping_changes(cx: &mut TestAppContext) {
    let (_workspace, _commands, cx) = open(cx);
    let quit = |cx: &mut VisualTestContext| {
        keys(&chord(Action::Quit), cx);
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, _| window.find("pending-question").label().map(str::to_owned))
    };
    assert_eq!(
        quit(cx).as_deref(),
        Some("sales.orders has pending changes")
    );
    click("pending-cancel".into(), cx);
    assert_eq!(cx.cx.windows().len(), 1);

    quit(cx);
    click_and_leave("pending-discard", cx);

    assert_eq!(cx.cx.windows().len(), 0);
}

/// As `click`, for a button that takes the window with it.
fn click_and_leave(id: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn managing_columns(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("columns-visible").is_some()
    })
}

#[gpui_kit::test]
fn the_palette_and_the_menu_manage_the_columns_of_the_focused_grid(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    focus_console(&workspace, cx);
    assert!(!command_enabled("Manage columns", cx));
    assert!(!menu_enabled("Manage columns", cx));

    focus_grid(&workspace, cx);
    run_command("Manage columns", cx);
    assert!(managing_columns(cx));
    keys("escape", cx);
    assert!(!managing_columns(cx));

    assert!(menu_enabled("Manage columns", cx));
    open_menu("Edit", cx);
    cx.update(|window, cx| window.render_frame(cx));
    click("manage_columns".into(), cx);
    assert!(managing_columns(cx));
}

#[gpui_kit::test]
fn the_columns_of_a_result_can_be_managed_but_not_its_rows(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    // The same panel shows a result as a console's does.
    let result = df_driver_api::RowSet {
        columns: page().window.columns,
        rows: page().window.rows,
        has_more: false,
    };
    let grid = grid(&workspace, cx);
    grid.update(cx, |grid, cx| grid.show_result(&result, cx));
    focus_grid(&workspace, cx);

    assert!(command_enabled("Manage columns", cx));
    assert!(!command_enabled("Add row", cx));
}
