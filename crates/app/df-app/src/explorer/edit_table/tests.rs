use df_core::CoreError;
use df_driver_api::{ColumnDefault, ColumnDefinition, Engine, TableDefinition};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use crate::backend::BrowseCommand;
use crate::explorer::mysql_tests;
use crate::explorer::tests::{
    Commands, browse, choose, click, dialog_open, label, objects, open_listing, press, table_id,
};

type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

fn definition() -> TableDefinition {
    let column = |name: &str, type_name: &str| ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        ..ColumnDefinition::default()
    };
    TableDefinition {
        columns: vec![column("id", "integer"), column("note", "text")],
        ..TableDefinition::default()
    }
}

/// Chooses "Edit table" on `s.t`, and returns the sender of its definition.
fn ask(commands: &mut Commands, cx: &mut VisualTestContext) -> Reply<TableDefinition> {
    choose(table_id(), "edit_table", cx);
    let BrowseCommand::TableDefinition(schema, table, reply) = browse(commands) else {
        panic!("expected a table to read");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
    reply
}

fn answer(commands: &mut Commands, cx: &mut VisualTestContext) {
    ask(commands, cx)
        .send(Ok(definition()))
        .expect("the dialog waits");
    cx.run_until_parked();
}

/// The dialog on `s.t`, with its columns read.
fn open(cx: &mut TestAppContext) -> (Commands, &mut VisualTestContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    answer(&mut commands, cx);
    (commands, cx)
}

/// Clicks the control `key` of the column `row`.
fn hit(key: &'static str, row: usize, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click((key, row), cx);
    });
    cx.run_until_parked();
}

/// Replaces what the input `key` of the column `row` holds.
fn retype_in(key: &'static str, row: usize, text: &str, cx: &mut VisualTestContext) {
    hit(key, row, cx);
    cx.simulate_keystrokes("secondary-a");
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn script(cx: &mut VisualTestContext) -> Option<String> {
    label("edit-table-script", cx)
}

/// What the input `key` of the column `row` holds, as a copy of all of it gives.
fn value(key: &'static str, row: usize, cx: &mut VisualTestContext) -> Option<String> {
    hit(key, row, cx);
    cx.simulate_keystrokes("secondary-a secondary-c");
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui_kit::test]
fn lists_the_columns_the_server_has(cx: &mut TestAppContext) {
    let (_commands, cx) = open(cx);

    for (row, name, data_type) in [(0, "id", "integer"), (1, "note", "text")] {
        assert_eq!(value("column-name", row, cx).as_deref(), Some(name));
        assert_eq!(value("column-type", row, cx).as_deref(), Some(data_type));
    }
    assert_eq!(script(cx), None, "nothing was changed yet");
}

#[gpui_kit::test]
fn the_script_has_the_changes_in_the_order_they_were_made(cx: &mut TestAppContext) {
    let (_commands, cx) = open(cx);

    retype_in("column-name", 0, "key", cx);
    retype_in("column-type", 0, "bigint", cx);
    press("add-column", cx);
    // The new column's name has the focus.
    cx.update(|window, cx| window.input("at", cx));
    assert_eq!(script(cx), None, "the new column has no type");
    retype_in("column-type", 2, "date", cx);
    hit("not-null", 2, cx);
    hit("drop-column", 1, cx);

    assert_eq!(
        script(cx).as_deref(),
        Some(
            "alter table s.t rename column id to key;\n\
             alter table s.t alter column key type bigint;\n\
             alter table s.t add column at date not null;\n\
             alter table s.t drop column note;"
        )
    );

    hit("restore-column", 1, cx);
    hit("remove-column", 2, cx);
    assert_eq!(
        script(cx).as_deref(),
        Some(
            "alter table s.t rename column id to key;\n\
             alter table s.t alter column key type bigint;"
        )
    );
}

#[gpui_kit::test]
fn a_change_sqlite_cannot_make_disables_apply(cx: &mut TestAppContext) {
    let (mut commands, cx) = mysql_tests::open(Engine::Sqlite, cx);
    answer(&mut commands, cx);

    retype_in("column-type", 0, "bigint", cx);

    assert_eq!(script(cx), None);
    assert_eq!(
        label("edit-table-refusal", cx).as_deref(),
        Some("SQLite cannot change the type of column id to bigint on an existing table")
    );
    press("edit-table-apply", cx);
    assert!(commands.try_recv().is_err());
}

/// Retypes `note`, a column with a default, and applies the script shown.
fn retype_and_apply(engine: Engine, cx: &mut TestAppContext) -> String {
    let (mut commands, cx) = mysql_tests::open(engine, cx);
    let mut table = definition();
    table.columns[1].not_null = true;
    table.columns[1].default = ColumnDefault::Expression("'none'".to_owned());
    ask(&mut commands, cx)
        .send(Ok(table))
        .expect("the dialog waits");
    cx.run_until_parked();

    retype_in("column-type", 1, "varchar(80)", cx);
    let shown = script(cx).expect("the script shows");
    press("edit-table-apply", cx);
    let BrowseCommand::RunScript(confirmation, _) = browse(&mut commands) else {
        panic!("expected a script to run");
    };
    assert_eq!(confirmation.script(), shown);
    shown
}

#[gpui_kit::test]
fn a_mysql_retype_repeats_what_the_column_has(cx: &mut TestAppContext) {
    assert_eq!(
        retype_and_apply(Engine::MySql, cx),
        "alter table `s`.`t` modify column `note` varchar(80) not null default 'none';"
    );
}

#[gpui_kit::test]
fn a_mariadb_retype_is_mysqls(cx: &mut TestAppContext) {
    assert_eq!(
        retype_and_apply(Engine::MariaDb, cx),
        "alter table `s`.`t` modify column `note` varchar(80) not null default 'none';"
    );
}

#[gpui_kit::test]
fn a_sql_server_retype_keeps_the_default(cx: &mut TestAppContext) {
    let script = retype_and_apply(Engine::SqlServer, cx);

    assert!(script.contains("alter table [s].[t] alter column [note] varchar(80) not null\n"));
    assert!(
        script.contains("N' default ''none'' for [note]'"),
        "{script}"
    );
}

#[gpui_kit::test]
fn an_unreadable_definition_offers_nothing_to_apply(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);

    ask(&mut commands, cx)
        .send(Err(CoreError::TableNotFound("s.t".into())))
        .expect("the dialog waits");

    assert_eq!(
        label("edit-table-unread", cx).as_deref(),
        Some("table s.t was not found")
    );
    assert!(!drawn("add-column", cx));
    assert!(!drawn("edit-table-apply", cx));
    press("edit-table-cancel", cx);
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn apply_sends_the_script_shown_and_then_lists_the_schema(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    hit("drop-column", 1, cx);
    let shown = script(cx);

    press("edit-table-apply", cx);
    let BrowseCommand::RunScript(confirmation, reply) = browse(&mut commands) else {
        panic!("expected a script to run");
    };
    assert_eq!(Some(confirmation.script().to_owned()), shown);
    // While it runs, the dialog stays and Cancel asks the server to stop.
    cx.simulate_keystrokes("escape");
    press("edit-table-cancel", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopAction));
    assert!(dialog_open(cx));

    reply
        .send(Err(CoreError::UnexpectedResult("still in use".into())))
        .expect("the explorer waits");
    let error = label("edit-table-error", cx).expect("the error shows");
    assert!(error.contains("still in use"), "{error}");

    press("edit-table-apply", cx);
    let BrowseCommand::RunScript(_, reply) = browse(&mut commands) else {
        panic!("expected a script to run");
    };
    reply.send(Ok(())).expect("the explorer waits");

    assert!(!dialog_open(cx));
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn cancel_and_escape_ask_before_losing_changes(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    hit("drop-column", 1, cx);

    press("edit-table-cancel", cx);
    assert!(dialog_open(cx));
    press("edit-table-keep", cx);
    assert!(script(cx).is_some(), "the change is still there");

    cx.simulate_keystrokes("escape");
    assert!(dialog_open(cx));
    assert!(drawn("edit-table-discard", cx));
    // A second Escape answers the question with "no".
    cx.simulate_keystrokes("escape");
    assert!(dialog_open(cx));
    assert!(!drawn("edit-table-discard", cx));

    press("edit-table-cancel", cx);
    press("edit-table-discard", cx);
    assert!(!dialog_open(cx));
    assert!(commands.try_recv().is_err(), "nothing was sent");
}

#[gpui_kit::test]
fn without_changes_cancel_and_escape_just_close(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    press("edit-table-cancel", cx);
    assert!(!dialog_open(cx));

    answer(&mut commands, cx);
    // A change that is typed back is no change.
    retype_in("column-name", 0, "key", cx);
    retype_in("column-name", 0, "id", cx);
    cx.simulate_keystrokes("escape");
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn escape_closes_while_the_columns_are_loading(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    let _reply = ask(&mut commands, cx);
    click("edit-table-cancel".into(), cx);
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn the_shortcut_edits_the_table_whose_data_a_click_opened(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    click(table_id(), cx);
    let BrowseCommand::OpenTable(..) = browse(&mut commands) else {
        panic!("expected the table's data to be opened");
    };

    cx.simulate_keystrokes("secondary-f6");

    assert!(dialog_open(cx));
    let BrowseCommand::TableDefinition(schema, table, _) = browse(&mut commands) else {
        panic!("expected a table to read");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
}
