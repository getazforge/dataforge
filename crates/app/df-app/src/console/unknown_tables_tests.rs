//! The marks under the tables the console's SQL names that their schema does not have.

use std::ops::Range;
use std::sync::Arc;

use df_core::ConnectionProfile;
use df_core::connection::{PasswordStorage, SavedProfile};
use df_core::workspace::QueryHistory;
use df_driver_api::{ConnectionConfig, Engine, SchemaObjects, SslMode, TableEntry};
use forge_secrets::MemoryStore;
use gpui_kit::component::Root;
use gpui_kit::component::highlighter::DiagnosticSeverity;
use gpui_kit::component::input::EditorState;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext};

use super::ConsolePanel;
use crate::backend::{ActiveSource, Backend, BrowseCommand, profile_store};
use crate::explorer::ExplorerPanel;
use crate::explorer::tests::{Commands, SEP, browse, click};
use crate::output::OutputPanel;
use crate::workspace::tests::{Folder, open_with, write};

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

/// Expands `catalog` in the explorer and answers with its objects.
pub(super) fn load_catalog(commands: &mut Commands, cx: &mut VisualTestContext) {
    click(format!("s{SEP}catalog").into(), cx);
    // The console's completions, asked for while typing, are left unanswered.
    let read = std::iter::from_fn(|| Some(browse(commands)))
        .find(|command| !matches!(command, BrowseCommand::Complete(_)));
    let Some(BrowseCommand::Schema(_, reply)) = read else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(catalog())).expect("it waits");
    cx.run_until_parked();
}

/// The app's window, with the active console's editor and `catalog` still unread.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<EditorState>, Commands, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    answer_schemas(&mut commands, cx);
    write(&workspace, "", cx);
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    cx.update(|window, cx| editor.focus_handle(cx).focus(window, cx));
    (editor, commands, cx)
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

/// A backend on a saved source of `engine`, which opens no session until asked to. The
/// fake backend is always PostgreSQL. `test` names the folder the source is saved in.
pub(super) fn saved_backend(engine: Engine, test: &str) -> Backend {
    let folder = Folder::new(&format!("{test}-{engine:?}"));
    let secrets = Arc::new(MemoryStore::default());
    let saved = SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: "saved".into(),
                engine,
                host: "127.0.0.1".into(),
                host_addr: None,
                port: 1,
                database: "shop".into(),
                user: None,
                read_only: false,
                ssl_mode: SslMode::Disable,
            },
            password: None,
            application_name: None,
            ssh: None,
        },
        storage: PasswordStorage::Session,
    };
    let store = profile_store(&folder.0, secrets.clone());
    store.save(&saved, None).expect("the folder is writable");
    let active = ActiveSource::first_saved(Some(&folder.0), secrets).expect("it was saved");
    Backend::start(Ok(active)).expect("the core thread starts")
}

/// A console on a saved source of `engine` beside an explorer that has read
/// `catalog`. No session is opened for a text that is not run.
fn console_on(
    engine: Engine,
    cx: &mut TestAppContext,
) -> (Entity<ConsolePanel>, &mut VisualTestContext) {
    let backend = saved_backend(engine, "unknown-tables");
    let (listing, mut commands) = Backend::fake();
    cx.update(gpui_kit::init);
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let output = cx.new(|cx| OutputPanel::new(listing.clone(), window, cx));
        let explorer = cx.new(|cx| ExplorerPanel::new(listing, engine, output, cx));
        let history = cx.new(|_| QueryHistory::default());
        let console =
            cx.new(|cx| ConsolePanel::new(1, None, backend, history, explorer.clone(), window, cx));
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
fn a_mysql_source_marks_nothing(cx: &mut TestAppContext) {
    assert!(marked_on(Engine::MySql, cx).is_empty());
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
            editors.open_script(script, window, cx);
        });
    });
    let editor = editors.read_with(cx, |editors, cx| {
        let console = editors.active_console().expect("it is active");
        console.read(cx).editor().clone()
    });

    assert_eq!(ranges(&editor, cx), [NAME]);
}
