//! The console of a MongoDB data source.

use df_driver_api::Engine;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;

use super::tests::sent;
use crate::backend::{Backend, QueryCommand};
use crate::workspace::tests::{click, open_with, write};

#[gpui_kit::test]
fn run_sends_the_whole_expression_under_the_caret(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::MongoDb);
    let (workspace, cx) = open_with(backend, cx);
    let expression = "db.orders\n  .find({at: \"a;b\"})\n  .limit(5)";
    write(&workspace, expression, cx);

    click("run", cx);

    let Some(QueryCommand::Run { sql, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };
    assert_eq!(sql, expression);
    cx.update(|window, cx| {
        window.render_frame(cx);
        for id in ["explain", "tx-mode", "commit", "rollback"] {
            assert!(window.try_find(id).is_none(), "{id}");
        }
    });
}
