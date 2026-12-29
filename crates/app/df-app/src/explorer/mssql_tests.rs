//! What the confirm dialog offers on SQL Server.

use df_driver_api::Engine;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;

use super::mysql_tests::open;
use super::tests::{
    SEP, browse, choose, click, dialog_open, label, press, routine_id, schema_id, table_id,
};
use crate::backend::BrowseCommand;

#[gpui_kit::test]
fn a_sql_server_truncate_opens_runnable_without_a_box(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(Engine::SqlServer, cx);

    choose(table_id(), "truncate", cx);

    assert!(dialog_open(cx));
    assert_eq!(label("restart-identity", cx), None);
    assert_eq!(label("confirm-refusal", cx), None);
    assert_eq!(label("confirm-warning", cx), None);
    let shown = label("confirm-statement", cx).expect("the statement shows");
    assert_eq!(shown, "truncate table [s].[t]");
    press("confirm-run", cx);
    let BrowseCommand::RunAction(confirmation, _) = browse(&mut commands) else {
        panic!("expected a statement to run");
    };
    assert_eq!(confirmation.statement(), shown);
}

#[gpui_kit::test]
fn a_sql_server_table_drop_offers_no_cascade(cx: &mut TestAppContext) {
    let (_commands, cx) = open(Engine::SqlServer, cx);

    choose(table_id(), "drop", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table [s].[t]")
    );
    assert_eq!(label("cascade", cx), None);
    assert_eq!(label("confirm-warning", cx), None);
}

#[gpui_kit::test]
fn a_sql_server_schema_drop_offers_no_box_and_warns_of_nothing(cx: &mut TestAppContext) {
    let (_commands, cx) = open(Engine::SqlServer, cx);

    choose(schema_id(), "drop", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop schema [s]")
    );
    assert_eq!(label("cascade", cx), None);
    assert_eq!(label("confirm-warning", cx), None);
}

#[gpui_kit::test]
fn a_sql_server_table_rename_writes_sp_rename(cx: &mut TestAppContext) {
    let (_commands, cx) = open(Engine::SqlServer, cx);

    choose(table_id(), "rename", cx);
    // The old name is selected, so typing replaces it.
    cx.update(|window, cx| window.input("u", cx));

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("exec sp_rename N'[s].[t]', N'u', 'OBJECT'")
    );
}

#[gpui_kit::test]
fn a_sql_server_schema_rename_is_refused_and_cannot_run(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(Engine::SqlServer, cx);

    choose(schema_id(), "rename", cx);

    assert_eq!(label("confirm-statement", cx), None);
    assert_eq!(
        label("confirm-refusal", cx).as_deref(),
        Some("`rename schema` is not supported on SQL Server")
    );
    press("confirm-run", cx);
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn a_sql_server_routine_is_dropped_without_cascade_and_not_renamed(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(Engine::SqlServer, cx);
    click(format!("0{SEP}g{SEP}s{SEP}routines").into(), cx);

    choose(routine_id(0), "rename", cx);
    assert!(!dialog_open(cx));
    cx.simulate_keystrokes("escape");

    choose(routine_id(0), "drop", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop function [s].[f]")
    );
    assert_eq!(label("cascade", cx), None);
    press("confirm-cancel", cx);

    choose(routine_id(1), "drop", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop procedure [s].[p]")
    );
    assert!(commands.try_recv().is_err());
}
