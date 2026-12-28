//! The buttons above the tree.

use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::test::TestWindowExt;

use super::{browse, objects, open, press, schema_id, table_id, view_id};
use crate::backend::BrowseCommand;

fn shows(id: gpui_kit::SharedString, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

#[gpui_kit::test]
fn the_filter_narrows_the_tree_until_it_is_closed(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    assert!(shows(table_id(), cx) && shows(view_id(), cx));

    press("explorer-filter", cx);
    cx.update(|window, cx| window.input("view", cx));
    assert!(!shows(table_id(), cx));
    assert!(shows(view_id(), cx));

    press("explorer-filter", cx);
    assert!(!shows("explorer-filter-field".into(), cx));
    assert!(shows(table_id(), cx) && shows(view_id(), cx));
}

#[gpui_kit::test]
fn collapse_all_leaves_only_the_schemas(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    press("explorer-collapse", cx);

    assert!(shows(schema_id(), cx));
    assert!(!shows(table_id(), cx));
}

#[gpui_kit::test]
fn refresh_all_lists_the_schemas_and_what_was_listed(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    press("explorer-refresh", cx);

    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["s".into()])).expect("the panel waits");
    let BrowseCommand::Schema(schema, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    assert_eq!(schema, "s");
    reply.send(Ok(objects())).expect("the panel waits");
    assert!(shows(table_id(), cx));
}
