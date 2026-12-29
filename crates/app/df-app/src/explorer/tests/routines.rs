//! Dropping and renaming functions and procedures on PostgreSQL.

use df_core::{ObjectKind, commands};
use df_driver_api::{Engine, RoutineKind, SchemaObjects};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{
    Commands, browse, choose, label, objects, open_listing, press, routine, routine_id, run_request,
};
use crate::backend::{BrowseCommand, SourceKey};
use crate::explorer::Node;
use crate::explorer::actions::can_run;

/// A window whose schema `s` holds two overloads of the function `add`.
fn open_overloads(cx: &mut TestAppContext) -> (Commands, &mut VisualTestContext) {
    let overloads = ["a integer", "a integer, b text"];
    let objects = SchemaObjects {
        routines: overloads
            .map(|arguments| routine("add", RoutineKind::Function, arguments))
            .into(),
        ..objects()
    };
    let (_, commands, cx) = open_listing(objects, cx);
    (commands, cx)
}

#[gpui_kit::test]
fn a_routine_drop_names_the_chosen_overload_and_lists_the_schema(cx: &mut TestAppContext) {
    let (mut commands, cx) = open_overloads(cx);

    choose(routine_id(0), "drop", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop function s.add(a integer)")
    );
    press("confirm-cancel", cx);

    choose(routine_id(1), "drop", cx);
    press("cascade", cx);
    press("confirm-run", cx);
    let (statement, reply) = run_request(&mut commands);
    assert_eq!(statement, "drop function s.add(a integer, b text) cascade");
    reply.send(Ok(())).expect("the explorer waits");
    cx.run_until_parked();

    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn a_routine_rename_names_its_overload_and_the_typed_name(cx: &mut TestAppContext) {
    let (_commands, cx) = open_overloads(cx);

    choose(routine_id(1), "rename", cx);
    cx.update(|window, cx| window.input("sum", cx));

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("alter function s.add(a integer, b text) rename to sum")
    );
}

#[test]
fn a_routine_found_by_name_cannot_be_dropped_or_renamed() {
    let node = Node {
        source: SourceKey::default(),
        kind: ObjectKind::Routine,
        schema: "s".into(),
        name: "f".into(),
        routine: None,
    };
    for command in commands::commands().iter().filter(|c| c.is_destructive()) {
        assert!(
            !can_run(command, &node, Engine::Postgres),
            "{}",
            command.id()
        );
    }
}
