//! The marks under the tables the console's SQL names that their schema does not have.

use std::ops::Range;

use df_core::CoreError;
use df_core::workspace::QueryHistory;
use df_driver_api::{Engine, SchemaObjects, TableEntry};
use gpui_kit::component::Root;
use gpui_kit::component::highlighter::DiagnosticSeverity;
use gpui_kit::component::input::EditorState;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext};

use tokio::sync::oneshot;

use super::ConsolePanel;
use crate::backend::{Backend, BrowseCommand, SourceKey, Sources};
use crate::explorer::ExplorerPanel;
use crate::explorer::tests::{Commands, browse};
use crate::output::OutputPanel;
use crate::workspace::tests::{open_with, write};

const UNKNOWN: &str = "select * from catalog.no_such_table;";
/// Where [`UNKNOWN`] names its table.
const NAME: Range<usize> = 22..35;

fn catalog() -> SchemaObjects {
    SchemaObjects {
        tables: vec![TableEntry {
            name: "categories".into(),
            ..TableEntry::default()
        }],
        ..SchemaObjects::default()
    }
}

/// Answers the explorer's list of schemas with `catalog`, whose objects stay unread.
fn answer_schemas(commands: &mut Commands, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let BrowseCommand::Schemas(reply) = browse(commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["catalog".into()])).expect("it waits");
    cx.run_until_parked();
}

/// Answers with the objects of `catalog`, which the explorer lists by itself.
pub(super) fn load_catalog(commands: &mut Commands, cx: &mut VisualTestContext) {
    list_catalog(catalog_request(commands), cx);
}

type Listing = oneshot::Sender<Result<SchemaObjects, CoreError>>;

pub(super) fn list_catalog(request: Listing, cx: &mut VisualTestContext) {
    request.send(Ok(catalog())).expect("it waits");
    cx.run_until_parked();
}

pub(super) fn catalog_request(commands: &mut Commands) -> Listing {
    // The console's completions, asked for while typing, are left unanswered.
    let read = std::iter::from_fn(|| Some(browse(commands)))
        .find(|command| !matches!(command, BrowseCommand::Complete(_)));
    let Some(BrowseCommand::Schema(_, reply)) = read else {
        panic!("expected the schema's objects");
    };
    reply
}

/// The app's window, with the active console's editor and `catalog` still unread.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<EditorState>, Commands, &mut VisualTestContext) {
    let (console, commands, cx) = open_console(cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    (editor, commands, cx)
}

/// An empty, focused console and what it sends.
pub(super) fn open_console(
    cx: &mut TestAppContext,
) -> (Entity<ConsolePanel>, Commands, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    answer_schemas(&mut commands, cx);
    write(&workspace, "", cx);
    let console = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").clone()
    });
    cx.update(|window, cx| console.focus_handle(cx).focus(window, cx));
    (console, commands, cx)
}

/// Types `text` at the caret.
fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// The byte ranges marked, each with its message.
pub(super) fn marks(
    editor: &Entity<EditorState>,
    cx: &mut VisualTestContext,
) -> Vec<(Range<usize>, String)> {
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let diagnostics = editor.diagnostics().expect("a code editor");
        diagnostics
            .iter()
            .inspect(|entry| assert_eq!(entry.severity, DiagnosticSeverity::Error))
            .map(|entry| (entry.range.clone(), entry.message.to_string()))
            .collect()
    })
}

fn ranges(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    marks(editor, cx)
        .into_iter()
        .map(|(range, _)| range)
        .collect()
}

#[gpui_kit::test]
fn loading_the_schema_marks_what_was_already_typed(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    type_text(UNKNOWN, cx);
    assert!(marks(&editor, cx).is_empty(), "catalog is not read yet");

    load_catalog(&mut commands, cx);

    // The popover reads Markdown, where the underscores are escaped.
    let message = r#"Table "no\_such\_table" not found in schema "catalog""#;
    assert_eq!(marks(&editor, cx), [(NAME, message.to_owned())]);
}

#[gpui_kit::test]
fn only_the_missing_table_is_marked_and_fixing_it_clears_the_mark(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    load_catalog(&mut commands, cx);

    type_text("select * from catalog.categories;", cx);
    assert!(marks(&editor, cx).is_empty());

    // Characters wider than a byte, before the name and on an earlier line.
    let text = "-- año\nselect 'ñ€𝄞' from catalog.nope";
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
    });
    let start = text.find("nope").expect("the name is there");
    let nope = start..start + "nope".len();
    assert_eq!(ranges(&editor, cx), [nope]);

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_all("select * from catalog.categories", window, cx)
        });
    });
    assert!(marks(&editor, cx).is_empty());
}

/// A console on a source of `engine` beside an explorer that has read `catalog`.
fn console_on(
    engine: Engine,
    cx: &mut TestAppContext,
) -> (Entity<ConsolePanel>, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(engine);
    cx.update(gpui_kit::init);
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let sources = cx.new(|_| Sources::from(backend.clone()));
        let output = cx.new(|cx| OutputPanel::new(&sources, window, cx));
        let explorer = cx.new(|cx| ExplorerPanel::new(sources, output, window, cx));
        let history = cx.new(|_| QueryHistory::default());
        let console =
            cx.new(|cx| ConsolePanel::new(1, None, backend, history, explorer.clone(), window, cx));
        explorer.update(cx, |explorer, cx| explorer.touch(SourceKey::default(), cx));
        built = Some(console);
        Root::new(explorer, window, cx)
    });
    let console = built.expect("the window is built");
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    answer_schemas(&mut commands, cx);
    load_catalog(&mut commands, cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.replace_all(UNKNOWN, window, cx));
    });
    (console, cx)
}

/// What a console on a source of `engine` marks in a text naming a missing table.
fn marked_on(engine: Engine, cx: &mut TestAppContext) -> Vec<Range<usize>> {
    let (console, cx) = console_on(engine, cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    ranges(&editor, cx)
}

#[gpui_kit::test]
fn a_postgres_source_marks_the_unknown_table(cx: &mut TestAppContext) {
    assert_eq!(marked_on(Engine::Postgres, cx), [NAME]);
}

#[gpui_kit::test]
fn a_mysql_source_marks_by_its_own_rules(cx: &mut TestAppContext) {
    let (console, cx) = console_on(Engine::MySql, cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    assert_eq!(ranges(&editor, cx), [NAME]);

    let text = "select 1 from CATALOG.`Categories` join `catalog`.`no such`";
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
    });
    let marked = ranges(&editor, cx).into_iter().map(|range| &text[range]);
    assert_eq!(marked.collect::<Vec<_>>(), ["`no such`"]);
}

#[gpui_kit::test]
fn a_mariadb_source_marks_the_unknown_table(cx: &mut TestAppContext) {
    assert_eq!(marked_on(Engine::MariaDb, cx), [NAME]);
}

#[gpui_kit::test]
fn a_sql_server_source_marks_the_unknown_table(cx: &mut TestAppContext) {
    assert_eq!(marked_on(Engine::SqlServer, cx), [NAME]);
}

#[gpui_kit::test]
fn a_sqlite_source_marks_nothing(cx: &mut TestAppContext) {
    assert!(marked_on(Engine::Sqlite, cx).is_empty());
}

#[gpui_kit::test]
fn a_console_opened_later_judges_its_script_at_once(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    answer_schemas(&mut commands, cx);
    load_catalog(&mut commands, cx);

    let editors = workspace.read_with(cx, |workspace, _| workspace.editors().clone());
    cx.update(|window, cx| {
        editors.update(cx, |editors, cx| {
            let script = super::Script {
                title: None,
                text: UNKNOWN.into(),
            };
            editors.open_script(script, Backend::disconnected(), window, cx);
        });
    });
    let editor = editors.read_with(cx, |editors, cx| {
        let console = editors.active_console().expect("it is active");
        console.read(cx).editor().clone()
    });

    assert_eq!(ranges(&editor, cx), [NAME]);
}
