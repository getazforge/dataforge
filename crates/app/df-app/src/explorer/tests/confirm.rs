//! The dialog that shows a drop, a truncate or a rename before it runs.

use df_driver_api::Engine;

use super::*;
use crate::explorer::mysql_tests;

#[gpui_kit::test]
fn drop_shows_its_statement_and_cascade_changes_it(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(table_id(), "drop", cx);

    assert!(dialog_open(cx));
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table s.t")
    );
    press("cascade", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table s.t cascade")
    );
}

#[gpui_kit::test]
fn truncate_offers_to_restart_identity(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(table_id(), "truncate", cx);
    press("restart-identity", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("truncate table s.t restart identity")
    );
}

#[gpui_kit::test]
fn renames_statement_follows_the_typed_name(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(view_id(), "rename", cx);
    // The old name is selected, so typing replaces it.
    cx.update(|window, cx| window.input("Older", cx));

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some(r#"alter view s."My View" rename to "Older""#)
    );
}

#[gpui_kit::test]
fn cancel_sends_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("confirm-cancel", cx);

    assert!(!dialog_open(cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn run_sends_the_statement_shown_and_then_lists_the_schema(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("cascade", cx);
    let shown = label("confirm-statement", cx);
    press("confirm-run", cx);
    let (statement, reply) = run_request(&mut commands);
    assert_eq!(Some(statement), shown);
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
fn a_schema_drop_lists_the_schemas_again(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(schema_id(), "drop", cx);
    press("confirm-run", cx);
    let (statement, reply) = run_request(&mut commands);
    assert_eq!(statement, "drop schema s");
    reply.send(Ok(())).expect("the explorer waits");
    cx.run_until_parked();

    assert!(matches!(browse(&mut commands), BrowseCommand::Schemas(_)));
}

#[gpui_kit::test]
fn a_servers_error_stays_in_the_dialog_and_cancel_stops_a_run(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("confirm-run", cx);
    let (_, reply) = run_request(&mut commands);
    // While it runs, the dialog stays and Cancel asks the server to stop.
    cx.simulate_keystrokes("escape");
    press("confirm-cancel", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopAction));
    assert!(dialog_open(cx));

    reply
        .send(Err(CoreError::UnexpectedResult("still in use".into())))
        .expect("the explorer waits");

    let error = label("confirm-error", cx).expect("the error shows");
    assert!(error.contains("still in use"), "{error}");
    assert!(dialog_open(cx));
    assert!(
        commands.try_recv().is_err(),
        "a failure lists nothing again"
    );
}

#[gpui_kit::test]
fn an_option_the_engine_lacks_is_refused_and_cannot_run(cx: &mut TestAppContext) {
    let (mut commands, cx) = mysql_tests::open(Engine::Sqlite, cx);

    choose(table_id(), "drop", cx);
    press("cascade", cx);

    assert_eq!(label("confirm-statement", cx), None);
    let refusal = label("confirm-refusal", cx).expect("the refusal shows");
    assert!(refusal.contains("cascade"), "{refusal}");
    press("confirm-run", cx);
    assert!(commands.try_recv().is_err());
}
