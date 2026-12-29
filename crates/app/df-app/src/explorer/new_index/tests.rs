use df_core::CoreError;
use df_driver_api::{ColumnInfo, TableDetails};
use gpui_kit::{TestAppContext, VisualTestContext};

use crate::backend::BrowseCommand;
use crate::data_sources::tests::{click as click_in, type_text};
use crate::explorer::tests::{
    Commands, browse, click, dialog_open, label, objects, open_listing, press, table_id,
};

/// Opens the dialog on `s.t (id, at)` from the "+".
fn open(cx: &mut TestAppContext) -> (Commands, &mut VisualTestContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    click(table_id(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));
    cx.simulate_keystrokes("alt-insert");
    type_text("index", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let BrowseCommand::TableDetails(schema, table, reply) = browse(&mut commands) else {
        panic!("expected the table's columns to be read");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
    let column = |name: &str| ColumnInfo {
        name: name.to_owned(),
        type_name: "integer".to_owned(),
        nullable: true,
        enum_labels: Vec::new(),
    };
    let details = TableDetails {
        columns: vec![column("id"), column("at")],
        ..TableDetails::default()
    };
    reply.send(Ok(details)).expect("the dialog waits");
    cx.run_until_parked();
    (commands, cx)
}

#[gpui_kit::test]
fn the_statement_follows_the_name_the_columns_and_unique(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    // The name has the focus.
    type_text("by_at", cx);
    assert_eq!(label("new-index-script", cx), None);
    press("new-index-create", cx);
    assert!(commands.try_recv().is_err());

    // In the order they are ticked.
    click_in(("index-column", 1_usize), cx);
    click_in(("index-column", 0_usize), cx);
    let script = |cx: &mut VisualTestContext| label("new-index-script", cx);
    assert_eq!(
        script(cx).as_deref(),
        Some("create index by_at on s.t (at, id);")
    );
    click_in(("index-column", 1_usize), cx);
    press("index-unique", cx);
    assert_eq!(
        script(cx).as_deref(),
        Some("create unique index by_at on s.t (id);")
    );
}

#[gpui_kit::test]
fn a_failure_stays_in_the_dialog_and_a_success_closes_it(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(cx);
    type_text("i", cx);
    click_in(("index-column", 0_usize), cx);

    press("new-index-create", cx);
    let BrowseCommand::RunScript(confirmation, reply) = browse(&mut commands) else {
        panic!("expected the index to be created");
    };
    assert_eq!(confirmation.script(), "create index i on s.t (id);");
    let error = CoreError::UnexpectedResult("relation \"i\" already exists".into());
    reply.send(Err(error)).expect("the dialog waits");
    let shown = label("new-index-error", cx).expect("the failure shows");
    assert!(shown.contains("already exists"), "{shown}");

    press("new-index-create", cx);
    let BrowseCommand::RunScript(_, reply) = browse(&mut commands) else {
        panic!("expected the index to be created");
    };
    reply.send(Ok(())).expect("the dialog waits");
    assert!(!dialog_open(cx));
    let BrowseCommand::Schema(schema, _) = browse(&mut commands) else {
        panic!("expected the schema to be listed again");
    };
    assert_eq!(schema, "s");
}
