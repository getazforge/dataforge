//! What the console's completion offers, against the fake backend.

use df_core::CoreError;
use df_core::completion::{Suggestion, SuggestionKind};
use df_driver_api::Engine;
use gpui_kit::component::input::{EditorState, Enter};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::tests::{press, sent};
use super::unknown_tables_tests::open;
use crate::backend::{Backend, BrowseCommand, Command, QueryCommand};
use crate::explorer::tests::Commands;
use crate::workspace::tests::{open_with, write};

type Reply = oneshot::Sender<Result<Vec<Suggestion>, CoreError>>;

fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// The last completion the console asked for, the one the editor still waits for: its
/// text with `|` at the caret.
fn asked(commands: &mut Commands, cx: &mut VisualTestContext) -> (String, Reply) {
    cx.run_until_parked();
    let sent = std::iter::from_fn(|| commands.try_recv().ok());
    let request = sent.filter_map(|command| match command {
        Command::Browse(BrowseCommand::Complete(request)) => Some(request),
        _ => None,
    });
    let request = request.last().expect("a completion was asked for");
    let mut text = request.text;
    text.insert(request.caret, '|');
    (text, request.reply)
}

fn answer(reply: Reply, suggestions: Vec<Suggestion>, cx: &mut VisualTestContext) {
    reply.send(Ok(suggestions)).expect("the editor still waits");
    cx.run_until_parked();
}

/// What the open menu lists, as `label` or `label: detail`; nothing when it is closed.
fn offered(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let menu = editor.completion_menu_state();
        let items = menu.items.iter().filter(|_| menu.open);
        items
            .map(|item| match &item.detail {
                Some(detail) => format!("{}: {detail}", item.label),
                None => item.label.clone(),
            })
            .collect()
    })
}

/// Accepts the menu's first item and returns the editor's text.
fn accept(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| window.render_frame(cx));
    // The action alone: the test platform also types the key's newline.
    cx.dispatch_action(Enter {
        secondary: false,
        shift: false,
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| editor.value().to_string())
}

fn column(name: &str, type_name: &str) -> Suggestion {
    Suggestion {
        name: name.to_owned(),
        kind: SuggestionKind::Column {
            type_name: type_name.to_owned(),
        },
        insert: name.to_owned(),
    }
}

fn named(kind: SuggestionKind, name: &str, insert: &str) -> Suggestion {
    Suggestion {
        name: name.to_owned(),
        kind,
        insert: insert.to_owned(),
    }
}

fn table(name: &str, insert: &str) -> Suggestion {
    named(SuggestionKind::Table, name, insert)
}

#[gpui_kit::test]
fn an_alias_and_a_dot_offer_its_columns_with_their_types(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    type_text("select * from catalog.categories c where c.", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert_eq!(text, "select * from catalog.categories c where c.|");
    let columns = vec![column("id", "integer"), column("name", "text")];
    answer(reply, columns.clone(), cx);
    assert_eq!(offered(&editor, cx), ["id: integer", "name: text"]);

    // The core is asked without the letter typed, which narrows the answer here.
    type_text("n", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert_eq!(text, "select * from catalog.categories c where c.|");
    answer(reply, columns, cx);
    assert_eq!(offered(&editor, cx), ["name: text"]);
    assert_eq!(
        accept(&editor, cx),
        "select * from catalog.categories c where c.name"
    );
}

#[gpui_kit::test]
fn after_join_the_suggestion_brings_its_on_condition(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let join = "sales.customers c on o.customer_id = c.id";
    type_text("select * from sales.orders o join ", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert_eq!(text, "select * from sales.orders o join |");
    let suggestions = vec![
        named(SuggestionKind::Join, "customers", join),
        table("items", "sales.items"),
    ];
    answer(reply, suggestions.clone(), cx);
    assert_eq!(
        offered(&editor, cx),
        [&format!("{join}: join"), "sales.items: table"]
    );

    // `c` would be taken as an alias in use if the core saw it.
    type_text("c", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert_eq!(text, "select * from sales.orders o join |");
    answer(reply, suggestions, cx);
    assert_eq!(
        offered(&editor, cx)[..2],
        [&format!("{join}: join"), "commit"]
    );
    assert_eq!(
        accept(&editor, cx),
        format!("select * from sales.orders o join {join}")
    );
}

#[gpui_kit::test]
fn after_from_the_tables_come_before_the_keywords(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let tables = vec![
        table("orders", "sales.orders"),
        table("customers", "sales.customers"),
    ];
    type_text("select * from ", cx);
    let (_, reply) = asked(&mut commands, cx);
    answer(reply, tables.clone(), cx);
    assert_eq!(
        offered(&editor, cx),
        ["sales.orders: table", "sales.customers: table"]
    );

    type_text("o", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert_eq!(text, "select * from |");
    answer(reply, tables, cx);
    assert_eq!(offered(&editor, cx)[..2], ["sales.orders: table", "order"]);
}

#[gpui_kit::test]
fn an_error_from_the_core_leaves_the_keywords(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    type_text("select * from o", cx);
    let (_, reply) = asked(&mut commands, cx);
    let error = CoreError::UnknownSchema("gone".into());
    reply.send(Err(error)).expect("the editor still waits");

    assert_eq!(offered(&editor, cx)[0], "order");
}

#[gpui_kit::test]
fn typing_goes_on_while_the_core_has_not_answered(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    type_text("select * from ", cx);
    let (_, slow) = asked(&mut commands, cx);

    type_text("x;", cx);

    assert_eq!(
        editor.read_with(cx, |editor, _| editor.value().to_string()),
        "select * from x;"
    );
    // Nobody waits for the first answer any more.
    assert!(slow.is_closed());
    assert!(offered(&editor, cx).is_empty());
}

/// An empty console on a source of `engine`, with the focus.
fn open_on(
    engine: Engine,
    cx: &mut TestAppContext,
) -> (Entity<EditorState>, Commands, &mut VisualTestContext) {
    let (backend, commands) = Backend::fake_on(engine);
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, "", cx);
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    cx.update(|window, cx| editor.focus_handle(cx).focus(window, cx));
    (editor, commands, cx)
}

#[gpui_kit::test]
fn mysql_mariadb_and_sql_server_offer_names_before_keywords(cx: &mut TestAppContext) {
    for (engine, insert) in [
        (Engine::MySql, "orders"),
        (Engine::MariaDb, "orders"),
        (Engine::SqlServer, "shop.orders"),
    ] {
        let (editor, mut commands, cx) = open_on(engine, cx);
        type_text("select * from o", cx);
        let (text, reply) = asked(&mut commands, cx);
        assert_eq!(text, "select * from |", "{engine}");
        answer(reply, vec![table("orders", insert)], cx);
        assert_eq!(
            offered(&editor, cx)[..2],
            [&format!("{insert}: table"), "order"]
        );
        assert_eq!(accept(&editor, cx), format!("select * from {insert}"));
    }
}

#[gpui_kit::test]
fn the_core_is_asked_on_behalf_of_the_console_whose_session_runs(cx: &mut TestAppContext) {
    let (_editor, mut commands, cx) = open_on(Engine::MySql, cx);
    type_text("use other", cx);
    press("run", cx);
    let Some(QueryCommand::Run { console, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };
    type_text("; select * from ", cx);
    let request = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|c| match c {
        Command::Browse(BrowseCommand::Complete(request)) => Some(request),
        _ => None,
    });
    assert_eq!(
        request.expect("a completion was asked for").console,
        console
    );
}

#[gpui_kit::test]
fn a_sqlite_source_offers_keywords_only(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open_on(Engine::Sqlite, cx);

    // Answered at once: nothing is asked of the server.
    type_text("select * from o", cx);
    assert_eq!(offered(&editor, cx)[0], "order");

    // A whole keyword is not made another by Enter.
    type_text("rder", cx);
    assert!(offered(&editor, cx).is_empty());

    // Only this dialect has it.
    type_text(" by x glo", cx);
    assert_eq!(offered(&editor, cx), ["glob"]);

    type_text(" x.", cx);
    assert!(offered(&editor, cx).is_empty());

    let mut sent = std::iter::from_fn(|| commands.try_recv().ok());
    assert!(!sent.any(|command| matches!(command, Command::Browse(BrowseCommand::Complete(_)))));
}

#[gpui_kit::test]
fn a_column_without_a_dot_waits_for_a_word(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    type_text("select * from orders o join customers c on true where ", cx);
    let columns = vec![
        Suggestion {
            insert: "o.id".to_owned(),
            ..column("id", "integer")
        },
        column("note", "text"),
    ];
    let (_, reply) = asked(&mut commands, cx);
    answer(reply, columns.clone(), cx);
    assert_eq!(offered(&editor, cx), Vec::<String>::new());

    type_text("i", cx);
    let (_, reply) = asked(&mut commands, cx);
    answer(reply, columns.clone(), cx);
    assert_eq!(offered(&editor, cx)[0], "o.id: integer");
    assert_eq!(
        accept(&editor, cx),
        "select * from orders o join customers c on true where o.id"
    );

    // No space is needed after an operator.
    type_text("=no", cx);
    let (text, reply) = asked(&mut commands, cx);
    assert!(text.ends_with("o.id=|"), "{text}");
    answer(reply, columns, cx);
    assert_eq!(offered(&editor, cx)[0], "note: text");
}

#[gpui_kit::test]
fn a_function_waits_for_a_word_and_is_accepted_with_its_parenthesis(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let total = vec![named(SuggestionKind::Function, "total", "sales.total(")];
    type_text("select ", cx);
    let (_, reply) = asked(&mut commands, cx);
    answer(reply, total.clone(), cx);
    assert!(offered(&editor, cx).is_empty());

    type_text("to", cx);
    let (_, reply) = asked(&mut commands, cx);
    answer(reply, total, cx);
    assert_eq!(offered(&editor, cx)[0], "sales.total: function");
    assert_eq!(accept(&editor, cx), "select sales.total(");
}
