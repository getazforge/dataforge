//! The designer on a table of the server.

use df_core::CoreError;
use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, IndexDefinition, TableDefinition,
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::tests::{
    click_box, create_request, designer_window, designers, keys, next_browse, press_node, script,
    sent_nothing_to_run,
};
use crate::backend::BrowseCommand;
use crate::data_sources::tests::{label as node_label, type_text};
use crate::explorer::tests::{
    Commands, choose, click, label, objects, open_listing, press, table_id,
};
use crate::workspace::Workspace;

/// `t (id integer not null primary key, note text default 'x' check (...))`, indexed.
fn definition() -> TableDefinition {
    let column = |name: &str, type_name: &str| ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        ..ColumnDefinition::default()
    };
    let constraint = |name: &str, definition: &str| ConstraintDefinition {
        name: name.to_owned(),
        definition: definition.to_owned(),
        references: None,
    };
    let mut note = column("note", "text");
    note.default = ColumnDefault::Expression("'x'".to_owned());
    let mut id = column("id", "integer");
    id.not_null = true;
    TableDefinition {
        columns: vec![id, note],
        constraints: vec![
            constraint("t_pkey", "PRIMARY KEY (id)"),
            constraint("t_note_check", "CHECK ((note <> ''))"),
        ],
        indexes: vec![IndexDefinition {
            schema: "s".to_owned(),
            name: "by_note".to_owned(),
            table: "t".to_owned(),
            unique: false,
            method: "btree".to_owned(),
            elements: "(lower(note))".to_owned(),
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        }],
        ..TableDefinition::default()
    }
}

/// Answers the request for the table's definition.
fn answer(commands: &mut Commands, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let BrowseCommand::TableDefinition(schema, table, reply) = next_browse(commands) else {
        panic!("expected the table to be read");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
    reply.send(Ok(definition())).expect("the designer waits");
    cx.run_until_parked();
}

/// "Edit table" on `s.t`, with its definition read.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &'static mut VisualTestContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    choose(table_id(), "edit_table", cx);
    answer(&mut commands, cx);
    (workspace, commands, designer_window("t", cx))
}

/// What the tree says at `row`.
fn node(row: usize, cx: &mut VisualTestContext) -> String {
    node_label(("designer-node", row), cx).expect("the node is drawn")
}

#[gpui_kit::test]
fn every_node_of_the_table_shows_and_nothing_is_to_be_run(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    let shown: Vec<_> = (0..11).map(|row| node(row, cx)).collect();
    assert_eq!(
        shown,
        [
            "t s",
            "columns 2",
            "id integer",
            "note text",
            "keys 1",
            "(id) primary key",
            "foreign keys",
            "indexes 1",
            "by_note",
            "checks 1",
            "note <> ''",
        ]
    );
    assert_eq!(script(cx), "");
    press("designer-create", cx);
    assert!(sent_nothing_to_run(&mut commands));
}

#[gpui_kit::test]
fn the_tree_marks_what_changed_and_a_removed_node_comes_back(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    // The note's column is made not null, and the index is removed.
    press_node(3, cx);
    press("designer-not-null", cx);
    assert_eq!(node(3, cx), "note text (changed)");
    press_node(8, cx);
    press("designer-remove", cx);
    assert_eq!(node(8, cx), "by_note (removed)");
    assert_eq!(
        script(cx),
        "drop index s.by_note;\nalter table s.t alter column note set not null;"
    );

    press_node(8, cx);
    press("designer-restore", cx);
    assert_eq!(node(8, cx), "by_note");
    assert_eq!(
        script(cx),
        "alter table s.t alter column note set not null;"
    );

    press_node(1, cx);
    press("designer-add", cx);
    type_text("at", cx);
    keys("enter", cx);
    type_text("date", cx);
    keys("escape", cx);
    keys("enter", cx);
    assert_eq!(node(4, cx), "at date (new)");
}

/// Picks the second column into a new unique key and applies.
fn add_primary_key_change(cx: &mut VisualTestContext) {
    press_node(5, cx);
    click_box(("designer-columns", 1), cx);
    press("designer-create", cx);
}

#[gpui_kit::test]
fn a_change_of_the_primary_key_is_asked_about_and_a_success_closes_the_window(
    cx: &mut TestAppContext,
) {
    let (workspace, mut commands, cx) = open(cx);
    add_primary_key_change(cx);
    assert!(label("production-statement", cx).is_some());
    assert!(sent_nothing_to_run(&mut commands));

    press("production-run", cx);
    let (sent, reply) = create_request(&mut commands);
    assert_eq!(
        sent,
        "alter table s.t drop constraint t_pkey;\nalter table s.t add constraint t_pkey primary key (id, note);"
    );
    let error = CoreError::UnexpectedResult("column contains null values".into());
    reply.send(Err(error)).expect("the designer waits");
    assert!(label("designer-error", cx).is_some());

    press("designer-create", cx);
    press("production-run", cx);
    let (_, reply): (_, oneshot::Sender<_>) = create_request(&mut commands);
    reply.send(Ok(())).expect("the designer waits");
    assert!(designers(&workspace, cx).is_empty());
    let BrowseCommand::Schema(schema, _) = next_browse(&mut commands) else {
        panic!("expected the schema to be listed again");
    };
    assert_eq!(schema, "s");
}

#[gpui_kit::test]
fn a_key_of_the_server_shows_its_name_and_is_renamed(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    press_node(5, cx);
    // Enter in the tree goes to the name.
    keys("enter end", cx);
    type_text("2", cx);
    assert_eq!(
        script(cx),
        "alter table s.t rename constraint t_pkey to t_pkey2;"
    );
}

#[gpui_kit::test]
fn a_new_index_from_the_plus_opens_on_the_table(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    click(table_id(), cx);
    assert!(matches!(
        next_browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));
    cx.simulate_keystrokes("alt-insert");
    type_text("index", cx);
    cx.simulate_keystrokes("enter");
    answer(&mut commands, cx);
    let cx = designer_window("t", cx);

    // Nothing was typed, so closing it would lose nothing.
    let designer = designers(&workspace, cx).remove(0);
    assert!(designer.read_with(cx, |designer, _| !designer.has_changes()));
    click_box(("designer-columns", 0), cx);
    assert_eq!(script(cx), "create index t_id_idx on s.t (id);");
}

#[gpui_kit::test]
fn a_table_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    choose(table_id(), "edit_table", cx);
    let BrowseCommand::TableDefinition(_, _, reply) = next_browse(&mut commands) else {
        panic!("expected the table to be read");
    };
    let error = CoreError::UnexpectedResult("permission denied".into());
    reply.send(Err(error)).expect("the designer waits");
    let main = cx;
    let cx = designer_window("t", main);

    let why = label("designer-unread", cx).expect("the reason shows");
    assert!(why.contains("permission denied"), "{why}");
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("designer-create").is_none());
    });

    // Asked for again, it is read again.
    choose(table_id(), "edit_table", main);
    answer(&mut commands, main);
    assert_eq!(node(0, designer_window("t", main)), "t s");
    assert_eq!(designers(&workspace, main).len(), 1);
}

#[gpui_kit::test]
fn a_table_has_one_designer_which_comes_to_the_front(cx: &mut TestAppContext) {
    let (workspace, mut commands, main) = open_listing(objects(), cx);
    choose(table_id(), "edit_table", main);
    answer(&mut commands, main);
    let cx = designer_window("t", main);
    // The tree has the keyboard: the table's own fields cannot be typed in.
    keys("down down", cx);
    press("designer-not-null", cx);
    let changed = script(cx);
    assert!(!changed.is_empty());
    main.update(|window, _| window.activate_window());

    choose(table_id(), "edit_table", main);

    main.run_until_parked();
    assert!(cx.update(|window, _| window.is_window_active()));
    assert_eq!(script(cx), changed);
    assert_eq!(designers(&workspace, main).len(), 1);
}
