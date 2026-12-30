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
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

pub(super) type Reply = oneshot::Sender<Result<(), CoreError>>;

pub(super) fn designers(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<Entity<TableDesigner>> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| workspace.editors().read(cx).designers())
}

/// The explorer's "New table" on the schema `s`.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "new_table", cx);
    assert_eq!(designers(&workspace, cx).len(), 1);
    (workspace, commands, cx)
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
fn fill(cx: &mut VisualTestContext) {
    for text in ["u", "id", "int"] {
        type_text(text, cx);
        keys("escape", cx);
        keys("enter", cx);
    }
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
    click_box(("designer-columns", 0_usize), cx);
    press("designer-ref-table", cx);
    type_text("par", cx);
    keys("enter", cx);
    let BrowseCommand::TableDetails(_, table, reply) = next_browse(&mut commands) else {
        panic!("expected the target's columns to be read");
    };
    assert_eq!(table, "parent");
    let column = ColumnInfo {
        name: "key".to_owned(),
        type_name: "integer".to_owned(),
        nullable: false,
        enum_labels: Vec::new(),
    };
    let details = TableDetails {
        columns: vec![column],
        ..TableDetails::default()
    };
    reply.send(Ok(details)).expect("the designer waits");
    cx.run_until_parked();
    click_box(("designer-ref-columns", 0_usize), cx);

    assert_eq!(
        script(cx),
        "create table s.u (\n    id int,\n    \
         foreign key (id) references s.parent (key)\n);"
    );
}

#[gpui_kit::test]
fn create_sends_the_script_shown_closes_the_tab_and_lists_the_schema(cx: &mut TestAppContext) {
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
fn a_refused_script_keeps_the_tab_and_cancel_stops_a_run(cx: &mut TestAppContext) {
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
    let (workspace, _commands, cx) = open(cx);
    press("designer-cancel", cx);
    assert!(designers(&workspace, cx).is_empty(), "nothing to lose");

    choose(schema_id(), "new_table", cx);
    type_text("u", cx);
    keys("escape", cx);
    assert_eq!(designers(&workspace, cx).len(), 1);
    press("designer-cancel", cx);
    assert!(dialog_open(cx));
    press("pending-cancel", cx);
    assert_eq!(designers(&workspace, cx).len(), 1);

    // Closing the window asks too, and discarding goes on to close it.
    let closed = std::rc::Rc::new(std::cell::Cell::new(false));
    let close = closed.clone();
    let may_close = workspace.update_in(cx, |workspace, window, cx| {
        workspace.editors().clone().update(cx, |editors, cx| {
            editors.may_close_window(move |_, _| close.set(true), window, cx)
        })
    });
    assert!(!may_close);
    press("pending-discard", cx);
    assert!(designers(&workspace, cx).is_empty());
    assert!(closed.get());
}

#[gpui_kit::test]
fn sqlite_offers_no_comment(cx: &mut TestAppContext) {
    let (backend, _commands) = Backend::fake_on(Engine::Sqlite);
    let (workspace, cx) = open_with(backend.clone(), cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.editors().clone().update(cx, |editors, cx| {
            let requested = DesignerRequested {
                backend,
                schema: "main".into(),
                target: Target::New,
            };
            editors.open_designer(&requested, window, cx);
        });
    });
    cx.run_until_parked();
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
