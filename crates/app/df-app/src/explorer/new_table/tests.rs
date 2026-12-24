use df_core::CoreError;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use crate::backend::BrowseCommand;
use crate::explorer::tests::{
    Commands, browse, choose, click, dialog_open, label, objects, open_listing, open_menu, press,
    schema_id, table_id,
};

type Reply = oneshot::Sender<Result<(), CoreError>>;

fn open(cx: &mut TestAppContext) -> (Commands, &mut VisualTestContext) {
    let (_, commands, cx) = open_listing(objects(), cx);
    (commands, cx)
}

/// Clicks the input `key` of the column `row` and types into it.
fn type_in(key: &'static str, row: usize, text: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click((key, row), cx);
    });
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

fn tick(key: &'static str, row: usize, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click((key, row), cx);
    });
    cx.run_until_parked();
}

fn script(cx: &mut VisualTestContext) -> Option<String> {
    label("new-table-script", cx)
}

/// Opens the dialog on `s` and fills in the table `u` with the column `id int`.
fn fill(cx: &mut VisualTestContext) {
    choose(schema_id(), "new_table", cx);
    // The table name has the focus.
    cx.update(|window, cx| window.input("u", cx));
    type_in("column-name", 0, "id", cx);
    type_in("column-type", 0, "int", cx);
}

/// The script sent to run, and the sender of its result.
fn create_request(commands: &mut Commands) -> (String, Reply) {
    let BrowseCommand::CreateTable(confirmation, reply) = browse(commands) else {
        panic!("expected a table to create");
    };
    (confirmation.script().to_owned(), reply)
}

#[gpui_kit::test]
fn only_a_schema_offers_a_new_table(cx: &mut TestAppContext) {
    let (_commands, cx) = open(cx);
    for (node, offered) in [(schema_id(), true), (table_id(), false)] {
        open_menu(node, cx);
        assert_eq!(
            cx.update(|window, _| { window.try_find("new_table").is_some() }),
            offered
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn the_script_follows_the_columns_and_the_primary_key(cx: &mut TestAppContext) {
    let (_commands, cx) = open(cx);
    fill(cx);
    assert_eq!(
        script(cx).as_deref(),
        Some("create table s.u (\n    id int\n);")
    );

    press("add-column", cx);
    // The new column's name has the focus.
    cx.update(|window, cx| window.input("at", cx));
    type_in("column-type", 1, "date default now()", cx);
    tick("not-null", 1, cx);
    assert_eq!(
        script(cx).as_deref(),
        Some("create table s.u (\n    id int,\n    at date default now() not null\n);")
    );

    tick("primary-key", 1, cx);
    tick("primary-key", 0, cx);
    assert_eq!(
        script(cx).as_deref(),
        Some(
            "create table s.u (\n    id int,\n    at date default now() not null,\n    \
             primary key (id, at)\n);"
        ),
        "the key follows the rows, not the ticks"
    );

    tick("remove-column", 0, cx);
    assert_eq!(
        script(cx).as_deref(),
        Some("create table s.u (\n    at date default now() not null,\n    primary key (at)\n);")
    );
}

#[gpui_kit::test]
fn create_waits_for_a_complete_design(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    let mut incomplete = |cx: &mut VisualTestContext| {
        assert_eq!(script(cx), None);
        press("new-table-create", cx);
        assert!(commands.try_recv().is_err());
    };
    choose(schema_id(), "new_table", cx);
    incomplete(cx);
    type_in("column-name", 0, "id", cx);
    type_in("column-type", 0, "int", cx);
    incomplete(cx);
    click("table-name".into(), cx);
    cx.update(|window, cx| window.input("u", cx));
    assert!(script(cx).is_some());

    press("add-column", cx);
    incomplete(cx);
    type_in("column-name", 1, "at", cx);
    incomplete(cx);

    tick("remove-column", 1, cx);
    tick("remove-column", 0, cx);
    incomplete(cx);
}

#[gpui_kit::test]
fn create_sends_the_script_shown_and_then_lists_the_schema(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    fill(cx);
    let shown = script(cx);

    press("new-table-create", cx);
    let (sent, reply) = create_request(&mut commands);
    assert_eq!(Some(sent), shown);
    assert!(
        commands.try_recv().is_err(),
        "nothing else until it answers"
    );

    reply.send(Ok(())).expect("the explorer waits");

    assert!(!dialog_open(cx));
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn a_failure_stays_in_the_dialog_and_cancel_stops_a_run(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    fill(cx);

    press("new-table-create", cx);
    let (_, reply) = create_request(&mut commands);
    // While it runs, the dialog stays and Cancel asks the server to stop.
    cx.simulate_keystrokes("escape");
    press("new-table-cancel", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopAction));
    assert!(dialog_open(cx));

    reply
        .send(Err(CoreError::UnexpectedResult("already exists".into())))
        .expect("the explorer waits");

    let error = label("new-table-error", cx).expect("the error shows");
    assert!(error.contains("already exists"), "{error}");
    assert!(dialog_open(cx));
    assert!(
        commands.try_recv().is_err(),
        "a failure lists nothing again"
    );

    // A change to the design drops the old failure.
    type_in("column-name", 0, "2", cx);
    assert_eq!(label("new-table-error", cx), None);
    press("new-table-cancel", cx);
    assert!(!dialog_open(cx));
}
