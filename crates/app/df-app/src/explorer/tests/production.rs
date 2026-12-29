//! Losing a table or a schema of a data source marked as production.

use super::*;
use crate::data_sources::tests::type_text;
use crate::workspace::event_tests::{PRODUCTION, label_source};

#[gpui_kit::test]
fn production_wants_the_name_typed_before_a_drop_or_a_truncate(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    label_source(PRODUCTION, cx);

    for (object, command, name) in [
        (table_id(), "drop", "t"),
        (table_id(), "truncate", "t"),
        (schema_id(), "drop", "s"),
    ] {
        choose(object, command, cx);
        press("confirm-run", cx);
        assert!(commands.try_recv().is_err(), "{command} needs its name");

        type_text(name, cx);
        press("confirm-run", cx);
        let (_, reply) = run_request(&mut commands);
        reply
            .send(Err(CoreError::UnexpectedResult("no".into())))
            .expect("the explorer waits");
        cx.run_until_parked();
        press("confirm-cancel", cx);
    }
}

#[gpui_kit::test]
fn a_view_of_production_drops_after_a_click(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    label_source(PRODUCTION, cx);

    choose(view_id(), "drop", cx);
    press("confirm-run", cx);

    run_request(&mut commands);
}
