use df_core::CoreError;
use df_driver_api::{ColumnInfo, Engine, TableDetails, TableEntry};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::{TableDesigner, Target};
use crate::backend::{Backend, BrowseCommand, Command};
use crate::data_sources::tests::type_text;
use crate::explorer::DesignerRequested;
use crate::explorer::tests::{
    Commands, choose, dialog_open, label, objects, open_listing, open_menu, press, schema_id,
    table_id,
};
use crate::windows::tests::window_where;
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

const NEW: &str = "New table";

pub(super) type Reply = oneshot::Sender<Result<(), CoreError>>;

pub(super) fn designers(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<Entity<TableDesigner>> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| workspace.windows().read(cx).designers())
}

/// The window of the designer of `table`, in front.
pub(crate) fn designer_window(
    table: &str,
    cx: &mut TestAppContext,
) -> &'static mut VisualTestContext {
    let title = format!("{table} [");
    let window = window_where(|shown| shown.starts_with(&title), cx);
    let window = window.expect("the window is open").into_mut();
    // Focus listeners only run in the active window.
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    window
}

/// The designer of `target` in the schema `s` of an `engine` server.
pub(super) fn open_on(
    engine: Engine,
    target: Target,
    cx: &mut TestAppContext,
) -> (Commands, &'static mut VisualTestContext) {
    let (backend, commands) = Backend::fake_on(engine);
    let (workspace, cx) = open_with(backend.clone(), cx);
    let title = match &target {
        Target::New => NEW.to_owned(),
        Target::Table { name, .. } => name.clone(),
    };
    workspace.update(cx, |workspace, cx| {
        workspace.windows().clone().update(cx, |windows, cx| {
            let requested = DesignerRequested {
                backend,
                schema: "s".into(),
                target,
            };
            windows.open_designer(&requested, cx);
        });
    });
    (commands, designer_window(&title, cx))
}

/// The designer of the explorer's "New table" on the schema `s`.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &'static mut VisualTestContext) {
    let (workspace, commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "new_table", cx);
    assert_eq!(designers(&workspace, cx).len(), 1);
    (workspace, commands, designer_window(NEW, cx))
}

pub(super) fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

pub(super) fn script(cx: &mut VisualTestContext) -> String {
    label("designer-script", cx).expect("the preview is open")
}

/// Types `u (id int)`; the table's name has the focus.
pub(super) fn fill(cx: &mut VisualTestContext) {
    for text in ["u", "id"] {
        type_text(text, cx);
        keys("enter", cx);
    }
    type_text("int", cx);
    // The first only closes what is offered.
    keys("escape", cx);
    keys("enter", cx);
}

/// The script sent to run, and the sender of its result.
pub(super) fn create_request(commands: &mut Commands) -> (String, Reply) {
    loop {
        let command = commands.try_recv().expect("the designer sent a script");
        if let Command::Browse(BrowseCommand::RunScript(confirmation, reply)) = command {
            return (confirmation.script().to_owned(), reply);
        }
    }
}

pub(super) fn sent_nothing_to_run(commands: &mut Commands) -> bool {
    std::iter::from_fn(|| commands.try_recv().ok())
        .all(|command| !matches!(command, Command::Browse(BrowseCommand::RunScript(..))))
}

#[gpui_kit::test]
fn only_a_schema_offers_a_new_table(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open_listing(objects(), cx);
    for (node, offered) in [(schema_id(), true), (table_id(), false)] {
        open_menu(node, cx);
        assert_eq!(
            cx.update(|window, _| window.try_find("new_table").is_some()),
            offered
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_table_is_typed_without_the_mouse(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    fill(cx);
    // Enter in the last column added another, with the focus on its name.
    type_text("label", cx);
    keys("enter", cx);
    type_text("tex", cx);
    // Enter takes the offer, and the next one goes on.
    keys("enter", cx);

    assert_eq!(
        script(cx),
        "create table s.u (\n    id int,\n    label text\n);"
    );
}

#[gpui_kit::test]
fn the_tools_change_the_tree_and_create_waits_for_a_complete_design(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    press("designer-create", cx);
    assert!(sent_nothing_to_run(&mut commands));

    fill(cx);
    // The column just added is blank: gone, it leaves the one typed.
    press("designer-remove", cx);
    press("designer-primary-key", cx);
    press("designer-not-null", cx);
    press("designer-duplicate", cx);
    press("designer-up", cx);
    assert_eq!(
        script(cx),
        "create table s.u (\n    id_2 int not null,\n    id int not null,\n    \
         primary key (id)\n);"
    );
    press("designer-down", cx);
    press("designer-remove", cx);
    assert_eq!(
        script(cx),
        "create table s.u (\n    id int not null,\n    primary key (id)\n);"
    );

    press("designer-preview", cx);
    assert_eq!(label("designer-script", cx), None);
}

#[gpui_kit::test]
fn a_foreign_key_picks_its_table_and_columns_from_the_server(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    fill(cx);
    press("designer-remove", cx);
    // Nodes: table, columns, id, keys, foreign keys.
    press_node(4, cx);
    press("designer-add", cx);
    offer_parent(&mut commands);
    pick("designer-ref-table", "par", cx);
    offer_parent_columns(&mut commands, cx);
    pick("designer-column-0", "i", cx);
    pick("designer-target-column-0", "k", cx);

    assert_eq!(
        script(cx),
        "create table s.u (\n    id int,\n    \
         foreign key (id) references s.parent (key)\n);"
    );
}

/// Types the start of an offer in the input and takes it.
fn pick(input: &'static str, start: &str, cx: &mut VisualTestContext) {
    press(input, cx);
    type_text(start, cx);
    keys("enter", cx);
}

/// Answers the request for the tables of the schema: `parent`.
fn offer_parent(commands: &mut Commands) {
    let tables = vec![TableEntry {
        name: "parent".into(),
        ..TableEntry::default()
    }];
    let mut listed = false;
    while let Ok(command) = commands.try_recv() {
        if let Command::Browse(BrowseCommand::Schema(_, reply)) = command {
            listed = true;
            let objects = df_driver_api::SchemaObjects {
                tables: tables.clone(),
                ..Default::default()
            };
            reply.send(Ok(objects)).expect("the designer waits");
        }
    }
    assert!(listed, "the schema's tables were asked for");
}

/// Answers the request for the columns of `parent`: `key` and `other`.
fn offer_parent_columns(commands: &mut Commands, cx: &mut VisualTestContext) {
    let BrowseCommand::TableDetails(_, table, reply) = next_browse(commands) else {
        panic!("expected the target's columns to be read");
    };
    assert_eq!(table, "parent");
    let columns = ["key", "other"].map(|name| ColumnInfo {
        name: name.to_owned(),
        type_name: "integer".to_owned(),
        nullable: false,
        enum_labels: Vec::new(),
    });
    let details = TableDetails {
        columns: columns.into(),
        ..TableDetails::default()
    };
    reply.send(Ok(details)).expect("the designer waits");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_foreign_key_has_a_name_actions_and_columns_in_pairs(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    fill(cx);
    type_text("at", cx);
    keys("enter", cx);
    type_text("int", cx);
    keys("escape", cx);
    // Nodes: table, columns, id, at, keys, foreign keys.
    press_node(5, cx);
    press("designer-add", cx);
    // The name has the keyboard.
    type_text("to_parent", cx);
    offer_parent(&mut commands);
    pick("designer-ref-table", "par", cx);
    offer_parent_columns(&mut commands, cx);
    pick("designer-column-0", "id", cx);
    pick("designer-target-column-0", "key", cx);

    // A pair is not half of one: the script waits for both of its columns.
    press("designer-pair-add", cx);
    type_text("at", cx);
    press("designer-create", cx);
    assert!(sent_nothing_to_run(&mut commands));
    // Down offers all there are, and `key` is taken by the first pair.
    press("designer-target-column-1", cx);
    keys("down enter", cx);

    for (menu, chosen) in [
        ("designer-on-delete", "down down down enter"),
        ("designer-on-update", "down down down down enter"),
    ] {
        press(menu, cx);
        keys(chosen, cx);
    }
    let create = |columns: &str, actions: &str| {
        format!(
            "create table s.u (\n    id int,\n    at int,\n    \
             constraint to_parent foreign key {columns}{actions}\n);"
        )
    };
    assert_eq!(
        script(cx),
        create(
            "(id, at) references s.parent (key, other)",
            " on delete cascade on update set null"
        )
    );

    click_box(("designer-pair-remove", 0), cx);
    for menu in ["designer-on-delete", "designer-on-update"] {
        press(menu, cx);
        keys("down enter", cx);
    }
    assert_eq!(script(cx), create("(at) references s.parent (other)", ""));

    // Another table has other columns.
    press("designer-ref-table", cx);
    type_text("2", cx);
    assert_eq!(script(cx), create("(at) references s.parent2 ()", ""));
}

#[gpui_kit::test]
fn create_sends_the_script_shown_closes_the_window_and_lists_the_schema(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    fill(cx);
    press("designer-remove", cx);
    let shown = script(cx);

    press("designer-create", cx);
    let (sent, reply) = create_request(&mut commands);
    assert_eq!(sent, shown);
    reply.send(Ok(())).expect("the designer waits");

    assert!(designers(&workspace, cx).is_empty());
    assert!(matches!(
        next_browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn a_refused_script_keeps_the_window_and_cancel_stops_a_run(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    fill(cx);
    press("designer-remove", cx);

    press("designer-create", cx);
    let (_, reply) = create_request(&mut commands);
    press("designer-cancel", cx);
    assert!(matches!(
        next_browse(&mut commands),
        BrowseCommand::StopAction
    ));
    assert_eq!(designers(&workspace, cx).len(), 1);

    reply
        .send(Err(CoreError::UnexpectedResult("already exists".into())))
        .expect("the designer waits");
    let error = label("designer-error", cx).expect("the error shows");
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(script(cx), "create table s.u (\n    id int\n);");

    // A change to the design drops the old failure.
    press("designer-not-null", cx);
    assert_eq!(label("designer-error", cx), None);
}

#[gpui_kit::test]
fn closing_a_changed_design_asks_first(cx: &mut TestAppContext) {
    let (workspace, _commands, main) = open_listing(objects(), cx);
    for close in ["cancel", "escape"] {
        choose(schema_id(), "new_table", main);
        let cx = designer_window(NEW, main);
        match close {
            "cancel" => press("designer-cancel", cx),
            _ => keys("escape", cx),
        }
        assert!(designers(&workspace, main).is_empty(), "nothing to lose");
    }

    choose(schema_id(), "new_table", main);
    let cx = designer_window(NEW, main);
    type_text("u", cx);
    keys("escape", cx);
    assert!(dialog_open(cx));
    press("pending-cancel", cx);
    assert!(!cx.simulate_close());
    press("pending-cancel", cx);
    assert_eq!(designers(&workspace, main).len(), 1);
    press("designer-cancel", cx);
    press("pending-discard", cx);
    assert!(designers(&workspace, main).is_empty());
}

#[gpui_kit::test]
fn closing_the_main_window_asks_in_each_designer(cx: &mut TestAppContext) {
    let (workspace, _commands, main) = open_listing(objects(), cx);
    for table in ["u", "v"] {
        choose(schema_id(), "new_table", main);
        type_text(table, designer_window(NEW, main));
    }

    assert!(!main.simulate_close());
    press("pending-discard", designer_window("u", main));
    press("pending-cancel", designer_window("v", main));
    assert_eq!(designers(&workspace, main).len(), 1, "v is kept");
    assert_eq!(main.windows().len(), 2, "and the main window with it");

    assert!(!main.simulate_close());
    press("pending-discard", designer_window("v", main));
    main.run_until_parked();
    assert!(main.windows().is_empty());
}

#[gpui_kit::test]
fn sqlite_offers_no_comment(cx: &mut TestAppContext) {
    let (_commands, cx) = open_on(Engine::Sqlite, Target::New, cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("designer-name").is_some());
        assert!(window.try_find("designer-comment").is_none());
    });
}

pub(super) fn press_node(row: usize, cx: &mut VisualTestContext) {
    click_box(("designer-row", row), cx);
}

pub(super) fn click_box(id: (&'static str, usize), cx: &mut VisualTestContext) {
    crate::data_sources::tests::click(id, cx);
}

/// The next command of the designer that is not about what it offers.
pub(super) fn next_browse(commands: &mut Commands) -> BrowseCommand {
    loop {
        match commands.try_recv().expect("the designer sent a command") {
            Command::Browse(BrowseCommand::Types(..) | BrowseCommand::Schemas(_)) => {}
            Command::Browse(command) => return command,
            _ => {}
        }
    }
}
