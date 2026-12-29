//! The key viewer against the fake backend.

use std::time::Duration;

use df_core::CoreError;
use df_driver_api::{Engine, HashFieldEdit, KeyContent, KeyValue, StreamEntry};
use gpui_kit::component::Root;
use gpui_kit::component::table::TableDelegate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot::Sender;

use super::{KeyViewer, expires_in};
use crate::backend::{Backend, BrowseCommand, Command, KeyAt};

type Commands = UnboundedReceiver<Command>;
type Reply = Sender<Result<KeyValue, CoreError>>;

fn at(key: &str) -> KeyAt {
    KeyAt {
        database: "0".into(),
        key: key.into(),
    }
}

fn value(content: KeyContent) -> KeyValue {
    KeyValue {
        content,
        expires_in: None,
        has_more: false,
    }
}

fn hash(fields: &[(&[u8], &[u8])]) -> KeyValue {
    let fields = fields.iter();
    value(KeyContent::Hash(
        fields.map(|(f, v)| (f.to_vec(), v.to_vec())).collect(),
    ))
}

/// A viewer reading the key `k`, and where its answer goes.
fn open(cx: &mut TestAppContext) -> (Entity<KeyViewer>, Commands, Reply, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::Redis);
    cx.update(gpui_kit::init);
    let mut viewer = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| KeyViewer::new(backend, window, cx));
        viewer = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    let viewer = viewer.expect("the window builds its view");
    viewer.update(cx, |viewer, cx| {
        viewer.open(viewer.source().clone(), at("k"), cx)
    });
    let reply = read(&mut commands, "k");
    (viewer, commands, reply, cx)
}

fn read(commands: &mut Commands, key: &str) -> Reply {
    match commands.try_recv() {
        Ok(Command::Browse(BrowseCommand::OpenKey(asked, reply))) => {
            assert_eq!(asked, at(key));
            reply
        }
        _ => panic!("expected a read of the key"),
    }
}

fn answer(reply: Reply, value: Result<KeyValue, CoreError>, cx: &mut VisualTestContext) {
    let _ = reply.send(value);
    cx.run_until_parked();
}

fn rows(viewer: &Entity<KeyViewer>, cx: &mut VisualTestContext) -> Vec<String> {
    viewer.read_with(cx, |viewer, cx| {
        let table = viewer.table.read(cx).delegate();
        let columns = table.columns_count(cx);
        (0..table.rows_count(cx))
            .map(|row| {
                let cells: Vec<_> = (0..columns)
                    .map(|column| table.cell_text(row, column, cx))
                    .collect();
                cells.join(" ")
            })
            .collect()
    })
}

fn label(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id)?.label().map(str::to_owned)
    })
}

/// Selects the cell and presses Enter on it.
fn edit(row: usize, column: usize, viewer: &Entity<KeyViewer>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let table = viewer.read(cx).table.clone();
        table.update(cx, |table, cx| {
            table.set_selected_cell(row, column, cx);
            gpui_kit::Focusable::focus_handle(table, cx).focus(window, cx);
        });
        window.render_frame(cx);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// What the open editor holds.
fn typed(viewer: &Entity<KeyViewer>, cx: &mut VisualTestContext) -> Option<String> {
    viewer.read_with(cx, |viewer, cx| {
        let editor = viewer.table.read(cx).delegate().editor.as_ref()?;
        Some(editor.text(cx))
    })
}

fn saved(commands: &mut Commands) -> (HashFieldEdit, Reply) {
    match commands.try_recv() {
        Ok(Command::Browse(BrowseCommand::EditField(asked, edit, reply))) => {
            assert_eq!(asked, at("k"));
            (edit, reply)
        }
        _ => panic!("expected an edit"),
    }
}

#[gpui_kit::test]
fn each_type_shows_what_it_holds(cx: &mut TestAppContext) {
    let (viewer, mut commands, mut reply, cx) = open(cx);
    let entry = StreamEntry {
        id: "1-0".into(),
        fields: vec![(b"f".to_vec(), b"v".to_vec())],
    };
    for (content, kind, shown) in [
        (KeyContent::String(b"x".to_vec()), "string", "x"),
        (KeyContent::List(vec![b"x".to_vec()]), "list", "0 x"),
        (KeyContent::Set(vec![b"x".to_vec()]), "set", "x"),
        (
            KeyContent::SortedSet(vec![(b"x".to_vec(), "1.5".into())]),
            "sorted set",
            "x 1.5",
        ),
        (KeyContent::Stream(vec![entry]), "stream", "1-0 f v"),
        (hash(&[(b"f", b"v")]).content, "hash", "f v"),
    ] {
        answer(reply, Ok(value(content)), cx);
        assert_eq!(label("key-type", cx).as_deref(), Some(kind));
        assert_eq!(rows(&viewer, cx), [shown], "{kind}");
        viewer.update(cx, |viewer, cx| {
            viewer.open(viewer.source().clone(), at("k"), cx)
        });
        reply = read(&mut commands, "k");
    }
    answer(reply, Ok(value(KeyContent::Other("ReJSON-RL".into()))), cx);
    assert_eq!(label("key-type", cx).as_deref(), Some("ReJSON-RL"));
    assert!(rows(&viewer, cx).is_empty());
}

#[gpui_kit::test]
fn the_header_says_when_the_key_expires_and_that_there_is_more(cx: &mut TestAppContext) {
    let (_viewer, _commands, reply, cx) = open(cx);
    let value = KeyValue {
        expires_in: Some(Duration::from_secs(300)),
        has_more: true,
        ..hash(&[(b"f", b"v")])
    };
    answer(reply, Ok(value), cx);
    assert_eq!(label("key-expiry", cx).as_deref(), Some("expires in 5 min"));
    assert_eq!(label("key-more", cx).as_deref(), Some("more on the server"));
}

#[test]
fn an_expiry_is_told_in_its_largest_unit() {
    for (seconds, text) in [
        (0, "expires in 0 s"),
        (59, "expires in 59 s"),
        (60, "expires in 1 min"),
        (7_200, "expires in 2 h"),
        (200_000, "expires in 2 d"),
    ] {
        assert_eq!(expires_in(Duration::from_secs(seconds)), text);
    }
}

#[gpui_kit::test]
fn enter_saves_a_field_and_shows_the_hash_read_again(cx: &mut TestAppContext) {
    let (viewer, mut commands, reply, cx) = open(cx);
    answer(reply, Ok(hash(&[(b"a", b"1"), (b"name", b"before")])), cx);
    edit(1, 1, &viewer, cx);
    assert_eq!(typed(&viewer, cx).as_deref(), Some("before"));
    cx.simulate_input("after");
    cx.simulate_keystrokes("enter");
    let (edit, reply) = saved(&mut commands);
    let expected = HashFieldEdit {
        field: b"name".to_vec(),
        old: b"before".to_vec(),
        new: b"after".to_vec(),
    };
    assert_eq!(edit, expected);
    // One save at a time.
    cx.simulate_keystrokes("enter");
    assert!(commands.try_recv().is_err());

    answer(reply, Ok(hash(&[(b"name", b"after")])), cx);
    assert_eq!(rows(&viewer, cx), ["name after"]);
    assert_eq!(typed(&viewer, cx), None);
}

#[gpui_kit::test]
fn a_double_click_opens_the_editor_of_a_value_only(cx: &mut TestAppContext) {
    let (viewer, _commands, reply, cx) = open(cx);
    answer(reply, Ok(hash(&[(b"name", b"before")])), cx);
    for (cell, opens) in [("key-cell-0-0", false), ("key-cell-0-1", true)] {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click(cell, cx);
        });
        cx.run_until_parked();
        assert_eq!(typed(&viewer, cx).is_some(), opens, "{cell}");
    }
}

#[gpui_kit::test]
fn escape_and_an_unchanged_value_send_nothing(cx: &mut TestAppContext) {
    let (viewer, mut commands, reply, cx) = open(cx);
    answer(reply, Ok(hash(&[(b"name", b"before")])), cx);
    edit(0, 1, &viewer, cx);
    cx.simulate_input("after");
    cx.simulate_keystrokes("escape");
    assert_eq!(typed(&viewer, cx), None);
    edit(0, 1, &viewer, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(typed(&viewer, cx), None);
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn only_a_hash_of_text_is_edited(cx: &mut TestAppContext) {
    let (viewer, mut commands, reply, cx) = open(cx);
    let bytes: &[u8] = b"\xff";
    answer(reply, Ok(hash(&[(b"f", bytes), (bytes, b"v")])), cx);
    for row in [0, 1] {
        edit(row, 1, &viewer, cx);
        assert_eq!(typed(&viewer, cx), None);
    }
    viewer.update(cx, |viewer, cx| {
        viewer.open(viewer.source().clone(), at("k"), cx)
    });
    let list = value(KeyContent::List(vec![b"x".to_vec()]));
    answer(read(&mut commands, "k"), Ok(list), cx);
    edit(0, 1, &viewer, cx);
    assert_eq!(typed(&viewer, cx), None);
}

#[gpui_kit::test]
fn a_value_of_several_lines_keeps_them(cx: &mut TestAppContext) {
    let (viewer, mut commands, reply, cx) = open(cx);
    answer(reply, Ok(hash(&[(b"f", b"a\n\tb")])), cx);
    edit(0, 1, &viewer, cx);
    assert_eq!(typed(&viewer, cx).as_deref(), Some("a\n\tb"));
    cx.simulate_input("x");
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("key-save", cx);
    });
    cx.run_until_parked();
    assert_eq!(saved(&mut commands).0.new, b"xa\n\tb");
}

#[gpui_kit::test]
fn a_failed_save_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (viewer, mut commands, reply, cx) = open(cx);
    answer(reply, Ok(hash(&[(b"name", b"before")])), cx);
    edit(0, 1, &viewer, cx);
    cx.simulate_input("after");
    cx.simulate_keystrokes("enter");
    let (_, reply) = saved(&mut commands);
    let error = CoreError::FieldChanged("name".into());
    let message = error.to_string();
    answer(reply, Err(error), cx);
    assert_eq!(label("key-error", cx), Some(message));
    assert_eq!(typed(&viewer, cx).as_deref(), Some("after"));
    // It can be sent again.
    cx.simulate_keystrokes("enter");
    assert_eq!(saved(&mut commands).0.new, b"after");
}

#[gpui_kit::test]
fn an_answer_for_a_key_no_longer_shown_is_dropped(cx: &mut TestAppContext) {
    let (viewer, mut commands, stale, cx) = open(cx);
    viewer.update(cx, |viewer, cx| {
        viewer.open(viewer.source().clone(), at("other"), cx)
    });
    let reply = read(&mut commands, "other");
    answer(reply, Ok(hash(&[(b"new", b"1")])), cx);
    answer(stale, Ok(hash(&[(b"old", b"1")])), cx);
    assert_eq!(rows(&viewer, cx), ["new 1"]);
}
