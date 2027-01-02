//! The console of a MongoDB data source.

use df_driver_api::Engine;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;

use super::tests::sent;
use crate::backend::{Backend, BrowseCommand, Command, QueryCommand};
use crate::data_sources::tests::label;
use crate::workspace::event_tests::{PRODUCTION, label_source};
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
        for id in [
            "explain",
            "explain-analyzed",
            "tx-mode",
            "commit",
            "rollback",
        ] {
            assert!(window.try_find(id).is_none(), "{id}");
        }
    });
}

#[gpui_kit::test]
fn typing_asks_for_names_and_offers_no_sql_keyword(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::MongoDb);
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, "", cx);

    cx.simulate_input("db.se");
    cx.run_until_parked();

    let asked =
        std::iter::from_fn(|| commands.try_recv().ok()).filter_map(|command| match command {
            Command::Browse(BrowseCommand::Complete(request)) => Some(request),
            _ => None,
        });
    let request = asked.last().expect("a completion was asked for");
    assert_eq!((request.text.as_str(), request.caret), ("db.", 3));
}

#[gpui_kit::test]
fn a_delete_without_a_filter_is_asked_about(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::MongoDb);
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, "db.orders.deleteMany({})", cx);

    click("run", cx);

    assert!(sent(&mut commands, cx).is_none(), "nothing runs unasked");
    let effects = label("production-effects", cx);
    assert_eq!(effects.as_deref(), Some("Delete every document of orders"));
    click("production-run", cx);
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Run { .. })
    ));
}

#[gpui_kit::test]
fn production_lets_a_read_run_unasked(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::MongoDb);
    let (workspace, cx) = open_with(backend, cx);
    label_source(PRODUCTION, cx);
    write(&workspace, "db.orders.find({})", cx);

    click("run", cx);

    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Run { .. })
    ));
}
