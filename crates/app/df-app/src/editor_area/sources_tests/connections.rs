//! When a source connects, fails or disconnects, and what is left of it.

use super::*;

#[gpui_kit::test]
fn only_the_source_that_is_used_connects(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);

    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Closed));
    assert!(asked(&mut south, cx).is_empty());

    // The first never answers, and the second connects all the same.
    click(root(SOUTH), cx);
    connect(&mut south, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Open));
    connect(&mut north, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Open));
}

#[gpui_kit::test]
fn a_source_that_failed_says_why_until_it_is_tried_again(cx: &mut TestAppContext) {
    let (workspace, [mut north, _], cx) = open(cx);
    let error = node(NORTH, "error");
    refuse(&mut north, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Failed));
    assert!(shows(error.clone(), cx));

    choose(root(NORTH), "source-connect", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert!(!shows(error, cx));
    connect(&mut north, cx);
    assert!(shows(node(NORTH, &format!("s{SEP}s")), cx));
}

#[gpui_kit::test]
fn disconnecting_asks_what_may_be_lost_and_ends_only_that_source(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    connect(&mut north, cx);
    write(&workspace, CHANGE, cx);
    begin(&mut north, cx);
    click(root(SOUTH), cx);
    connect(&mut south, cx);

    choose(root(NORTH), "source-disconnect", cx);
    assert!(shows("layout-submit", cx));
    click("layout-cancel", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Open));

    choose(root(NORTH), "source-disconnect", cx);
    click("layout-submit", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Closed));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Open));
    let ended = asked(&mut north, cx);
    assert!(matches!(ended.last(), Some(Command::EndSessions)));
    assert!(asked(&mut south, cx).is_empty());
    assert!(!shows(node(NORTH, &format!("s{SEP}s")), cx));

    // A run uses it again.
    click("run", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
}

#[gpui_kit::test]
fn a_key_read_before_its_source_disconnected_cannot_be_changed(cx: &mut TestAppContext) {
    let (redis, mut commands) = Backend::fake_as(key(NORTH), "north", Engine::Redis);
    let (workspace, cx) = open_in(redis.clone(), None, cx);
    let at = KeyAt {
        database: "0".into(),
        key: b"k".to_vec(),
    };
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    output.update(cx, |output, cx| output.open_key(redis, at, cx));
    let read = asked(&mut commands, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::OpenKey(_, reply)) => Some(reply),
            _ => None,
        });
    let value = KeyValue {
        content: KeyContent::Hash(vec![(b"f".to_vec(), b"v".to_vec())]),
        expires_in: None,
        has_more: false,
    };
    let sent = read.expect("the key is read").send(Ok(value));
    sent.expect("the viewer waits");
    assert!(shows("key-type", cx));

    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    sources.update(cx, |sources, cx| sources.disconnect(key(NORTH), cx));

    assert!(!shows("key-type", cx));
}
