use df_core::CoreError;
use df_driver_api::{Engine, KeyEntry, KeyKind, KeyPage};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::initial_database;
use crate::backend::{Backend, BrowseCommand, KeyAt, KeySearch};
use crate::data_sources::tests::label;
use crate::explorer::tests::{Commands, browse, press};
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

/// The database the fixture's data source names.
const OWN: &str = "shop";

type Reply<T> = tokio::sync::oneshot::Sender<Result<T, CoreError>>;

/// A window on a Redis source, whose databases are its own and `3` are listed.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::Redis);
    let (workspace, cx) = open_with(backend, cx);
    list_databases(&mut commands);
    cx.run_until_parked();
    (workspace, commands, cx)
}

fn list_databases(commands: &mut Commands) {
    let BrowseCommand::Schemas(reply) = browse(commands) else {
        panic!("expected the databases");
    };
    let names = vec![OWN.into(), "3".into()];
    reply.send(Ok(names)).expect("the panel waits");
}

fn searched(commands: &mut Commands) -> (KeySearch, Reply<KeyPage>) {
    let BrowseCommand::Keys(search, reply) = browse(commands) else {
        panic!("expected a search");
    };
    (search, reply)
}

fn search(database: &str, pattern: &str, cursor: u64) -> KeySearch {
    KeySearch {
        database: database.into(),
        pattern: pattern.into(),
        cursor,
    }
}

fn page(keys: &[&str], next: Option<u64>) -> KeyPage {
    let entry = |key: &&str| KeyEntry {
        key: key.as_bytes().to_vec(),
        kind: KeyKind::Hash,
    };
    KeyPage {
        keys: keys.iter().map(entry).collect(),
        next,
    }
}

fn answer(reply: Reply<KeyPage>, page: KeyPage) {
    reply.send(Ok(page)).expect("the panel waits");
}

fn keys(cx: &mut VisualTestContext) -> Vec<String> {
    (0..)
        .map_while(|ix: usize| label(("key", ix), cx))
        .collect()
}

fn type_pattern(pattern: &str, cx: &mut VisualTestContext) {
    press("keys-pattern", cx);
    cx.simulate_keystrokes("secondary-a");
    cx.update(|window, cx| window.input(pattern, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[test]
fn a_source_without_a_database_starts_on_the_first() {
    assert_eq!(initial_database(""), "0");
    assert_eq!(initial_database("3"), "3");
}

#[gpui_kit::test]
fn the_keys_are_listed_page_by_page_each_once(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    assert_eq!(label("keys-waiting", cx).as_deref(), Some("loading…"));
    let (first, reply) = searched(&mut commands);
    assert_eq!(first, search(OWN, "", 0));
    answer(reply, page(&["user:1", "user:2"], Some(7)));
    assert_eq!(keys(cx), ["user:1", "user:2"]);

    press("keys-more", cx);
    let (more, reply) = searched(&mut commands);
    assert_eq!(more, search(OWN, "", 7));
    answer(reply, page(&["user:2", "user:3"], None));
    assert_eq!(keys(cx), ["user:1", "user:2", "user:3"]);
    assert_eq!(label("keys-more", cx), None);
}

#[gpui_kit::test]
fn an_empty_page_can_still_have_more(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    answer(searched(&mut commands).1, page(&[], Some(9)));
    assert_eq!(label("keys-empty", cx), None);

    press("keys-more", cx);
    let (more, reply) = searched(&mut commands);
    assert_eq!(more.cursor, 9);
    answer(reply, page(&[], None));
    assert_eq!(label("keys-empty", cx).as_deref(), Some("No keys"));
}

#[gpui_kit::test]
fn a_pattern_is_searched_on_enter_and_an_older_answer_is_dropped(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let (_, late) = searched(&mut commands);

    type_pattern("tag*", cx);
    let (found, reply) = searched(&mut commands);
    assert_eq!(found, search(OWN, "tag*", 0));
    answer(reply, page(&["tags"], None));
    answer(late, page(&["user:1"], None));

    assert_eq!(keys(cx), ["tags"]);
}

#[gpui_kit::test]
fn another_database_is_searched_with_the_same_pattern(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    answer(searched(&mut commands).1, page(&["user:1"], None));
    type_pattern("u*", cx);
    answer(searched(&mut commands).1, page(&["user:1"], None));

    press("keys-database", cx);
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();

    assert_eq!(searched(&mut commands).0, search("3", "u*", 0));
}

#[gpui_kit::test]
fn a_click_opens_the_key(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    answer(
        searched(&mut commands).1,
        page(&["user:1", "cf:edit"], None),
    );
    assert_eq!(keys(cx).len(), 2);

    cx.update(|window, cx| window.click(("key", 1_usize), cx));
    cx.run_until_parked();

    let BrowseCommand::OpenKey(at, _) = browse(&mut commands) else {
        panic!("expected the key to be opened");
    };
    let key = b"cf:edit".to_vec();
    let database = OWN.to_owned();
    assert_eq!(at, KeyAt { database, key });
}

#[gpui_kit::test]
fn an_error_shows_until_a_refresh_lists_the_keys(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let (_, reply) = searched(&mut commands);
    reply.send(Err(CoreError::NoKeys)).expect("the panel waits");
    let shown = label("keys-error", cx).expect("the error shows");
    assert!(shown.starts_with("error: "), "{shown}");
    assert_eq!(label("keys-empty", cx), None);

    press("explorer-refresh", cx);
    list_databases(&mut commands);
    cx.run_until_parked();
    answer(searched(&mut commands).1, page(&["user:1"], None));
    assert_eq!(label("keys-error", cx), None);
    assert_eq!(keys(cx), ["user:1"]);
}
