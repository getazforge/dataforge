//! What the "+" opens.

use df_driver_api::Engine;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{Commands, browse, click, dialog_open, open, press, schema_id, table_id};
use crate::backend::{Backend, BrowseCommand};
use crate::data_sources::tests::{click as click_in, label, offered, type_text};
use crate::palette::tests::{command_enabled, run_command};
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in, open_with, shown};

/// Chooses `title` in the popup, opened with the shortcut of the focused explorer.
fn create(title: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("alt-insert");
    type_text(title, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// The name and the text of the active console.
fn console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, String) {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let console = console.expect("a console").read(cx);
        let text = console.editor().read(cx).value().to_string();
        (console.name().to_string(), text)
    })
}

/// [`open`] on `engine`, with the schemas listed and none expanded.
fn open_on<'a>(
    engine: Engine,
    schemas: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Commands, &'a mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(engine);
    let (workspace, cx) = open_with(backend, cx);
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    let schemas = schemas.iter().map(|name| name.to_string()).collect();
    reply.send(Ok(schemas)).expect("the panel waits");
    cx.run_until_parked();
    (workspace, commands, cx)
}

#[gpui_kit::test]
fn the_entries_are_the_engines_and_typing_filters_them(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open_on(Engine::Sqlite, &["main"], cx);

    press("explorer-add", cx);
    assert_eq!(
        offered(cx),
        [
            "Query console",
            "Table",
            "View",
            "Column",
            "Index",
            "Trigger",
            "Data source"
        ]
    );
    type_text("IN", cx);
    assert_eq!(offered(cx), ["Index"]);
    cx.simulate_keystrokes("escape");
    assert_eq!(offered(cx), [""; 0]);
}

#[gpui_kit::test]
fn an_engine_without_sql_offers_a_console_and_a_data_source(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open_on(Engine::MongoDb, &["shop"], cx);
    press("explorer-add", cx);
    assert_eq!(offered(cx), ["Query console", "Data source"]);
}

#[gpui_kit::test]
fn a_template_opens_in_a_console_on_the_selected_table_and_runs_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click(table_id(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));

    // What a table holds comes first.
    cx.simulate_keystrokes("alt-insert");
    assert_eq!(offered(cx)[..2], ["Query console", "Column"]);
    cx.simulate_keystrokes("escape");
    create("column", cx);

    let (name, text) = console(&workspace, cx);
    assert_eq!(name, "new_column.sql");
    assert_eq!(text, "alter table s.t add column new_column varchar(100);");
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn escape_gives_the_focus_back_to_the_tree(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    click(schema_id(), cx);
    let before = cx.update(|window, cx| window.focused(cx));
    cx.simulate_keystrokes("alt-insert");
    assert!(!offered(cx).is_empty());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(before.is_some() && before == cx.update(|window, cx| window.focused(cx)));
}

#[gpui_kit::test]
fn a_table_opens_its_dialog_in_the_engines_own_schema(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_on(Engine::Postgres, &["audit", "public"], cx);

    run_command("New", cx);
    type_text("table", cx);
    cx.simulate_keystrokes("enter");

    assert!(dialog_open(cx));
    type_text("u", cx);
    click_in(("column-name", 0usize), cx);
    type_text("id", cx);
    click_in(("column-type", 0usize), cx);
    type_text("int", cx);
    let script = label("new-table-script", cx).expect("the script shows");
    assert!(script.starts_with("create table public.u"), "{script}");
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn without_a_selection_a_table_goes_in_the_sources_own_database(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open_on(Engine::MariaDb, &["audit", "shop"], cx);

    run_command("New", cx);
    type_text("table", cx);
    cx.simulate_keystrokes("enter");

    type_text("u", cx);
    click_in(("column-name", 0usize), cx);
    type_text("id", cx);
    click_in(("column-type", 0usize), cx);
    type_text("int", cx);
    let script = label("new-table-script", cx).expect("the script shows");
    assert!(script.starts_with("create table `shop`.`u`"), "{script}");
}

#[gpui_kit::test]
fn the_command_opens_the_explorer_it_is_in(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    press("toggle-explorer", cx);
    assert!(!shown(cx)[0]);

    run_command("New", cx);

    assert!(shown(cx)[0]);
    assert!(offered(cx).contains(&"Query console".to_owned()));
}

#[gpui_kit::test]
fn a_new_query_console_is_empty(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    click(schema_id(), cx);
    create("console", cx);
    assert_eq!(
        console(&workspace, cx),
        ("Console 2".to_owned(), String::new())
    );
}

#[gpui_kit::test]
fn a_new_query_file_opens_where_the_project_keeps_files(cx: &mut TestAppContext) {
    let folder = Folder::new("new-file");
    let (backend, _commands) = Backend::fake_on(Engine::Postgres);
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);

    run_command("New", cx);
    type_text("query file", cx);
    cx.simulate_keystrokes("enter");

    assert_eq!(
        console(&workspace, cx),
        ("query_1.sql".to_owned(), String::new())
    );
}

#[gpui_kit::test]
fn with_no_data_source_there_is_still_a_way_to_add_one(cx: &mut TestAppContext) {
    let nothing = || Backend::start(Err(crate::backend::NO_SOURCE.to_owned())).expect("no core");
    // Nothing can be saved, so there are no tiles.
    let (_, window) = open_in(nothing(), None, cx);
    press("explorer-add", window);
    assert_eq!(offered(window), ["Query console", "Data source"]);

    // The tiles are the way in themselves.
    let folder = Folder::new("new-tiles");
    let (_, window) = open_in(nothing(), Some(folder.0.clone()), cx);
    assert!(!command_enabled("New", window));
    assert!(label(("engine-tile", 0usize), window).is_some());
}
