//! What the explorer offers on MongoDB, which has collections and no SQL.

use df_driver_api::Engine;
use gpui_kit::TestAppContext;

use super::mysql_tests::open_group;
use super::tests::{browse, choose, dialog_open, table_id};
use crate::backend::BrowseCommand;

#[gpui_kit::test]
fn a_collection_opens_and_offers_no_sql(cx: &mut TestAppContext) {
    let (mut commands, cx) = open_group(Engine::MongoDb, "collections", cx);

    for command in ["drop", "truncate", "edit_table"] {
        choose(table_id(), command, cx);
        assert!(!dialog_open(cx), "{command}");
        cx.simulate_keystrokes("escape");
    }

    choose(table_id(), "refresh", cx);
    let BrowseCommand::Schema(schema, _) = browse(&mut commands) else {
        panic!("expected the collections to be listed again");
    };
    assert_eq!(schema, "s");
}
