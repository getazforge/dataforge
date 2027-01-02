mod tabs;

use std::path::Path;

use df_core::dump::{DumpFormat, DumpOptions, RestoreOptions, ToolRun, read_script};
use df_driver_api::Engine;
use gpui_kit::component::Root;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, Empty, Entity, Role, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::DumpOf;
use super::dialog::DumpView;
use crate::backend::{Backend, BrowseCommand, Command, ToolJob, ToolRequest};
use crate::dialog::open_dialog;
use crate::explorer::mysql_tests;
use crate::explorer::tests::{
    Commands, SEP, browse, choose, click, dialog_open, label, objects, open_listing, press,
    schema_id,
};
use crate::notifications;
use crate::palette::tests::run_command;
use crate::workspace::event_tests::{PRODUCTION, label_source};
use crate::workspace::tests::Folder;

type Reply = oneshot::Sender<Result<ToolRun, df_core::CoreError>>;

/// Answers what the dialog asks until it asks for no more, and returns the job it asked
/// about last.
fn settle_job(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<ToolJob> {
    settle_job_on(Engine::Postgres, commands, cx)
}

/// [`settle_job`] for a source of `engine`.
fn settle_job_on(
    engine: Engine,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> Option<ToolJob> {
    let mut last = None;
    cx.run_until_parked();
    while let Ok(command) = commands.try_recv() {
        match command {
            Command::Browse(BrowseCommand::ToolCommand(job, reply)) => {
                // Dropped when something else was chosen meanwhile.
                let _ = reply.send(Ok("the command line".into()));
                last = Some(job);
            }
            Command::Browse(BrowseCommand::ReadScript(options, reply)) => {
                let runtime = tokio::runtime::Runtime::new().expect("a runtime starts");
                let script = runtime.block_on(read_script(engine, &options));
                reply.send(script).expect("the dialog waits");
            }
            Command::Browse(BrowseCommand::Schema(_, reply)) => {
                let _ = reply.send(Ok(objects()));
            }
            _ => {}
        }
        cx.run_until_parked();
    }
    last
}

fn settle(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<DumpOptions> {
    match settle_job(commands, cx)? {
        ToolJob::Dump(options) => Some(options),
        ToolJob::Restore(_) => panic!("expected a dump"),
    }
}

fn settle_restore(commands: &mut Commands, cx: &mut VisualTestContext) -> RestoreOptions {
    match settle_job(commands, cx) {
        Some(ToolJob::Restore(options)) => options,
        other => panic!("expected a restore, got {other:?}"),
    }
}

fn enabled(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).disabled() != Some(true)
    })
}

fn type_path(field: &'static str, path: &Path, cx: &mut VisualTestContext) {
    press(field, cx);
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input(&path.to_string_lossy());
    cx.run_until_parked();
}

/// Names a program that is there and a file of `folder`.
fn fill(folder: &Folder, cx: &mut VisualTestContext) {
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    let program = std::env::current_exe().expect("the tests are a program");
    type_path("dump-program", &program, cx);
    type_path("dump-path", &folder.0.join("s.sql"), cx);
}

/// Presses Dump and takes what is sent.
fn run(commands: &mut Commands, cx: &mut VisualTestContext) -> (ToolRequest, Reply) {
    press("dump-run", cx);
    sent(commands, cx)
}

/// The run that was asked for, with no dialog left.
fn sent(commands: &mut Commands, cx: &mut VisualTestContext) -> (ToolRequest, Reply) {
    assert!(!dialog_open(cx));
    let sent = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::RunTool(request, reply)) => Some((request, reply)),
        _ => None,
    });
    sent.expect("expected a tool to run")
}

fn ended(exit_code: i32, stderr: &str) -> ToolRun {
    ToolRun {
        command_line: String::new(),
        exit_code: Some(exit_code),
        stdout: String::new(),
        stderr: stderr.into(),
        left_out: Vec::new(),
        overridden: Vec::new(),
        refused_trusted: false,
    }
}

fn told(cx: &mut VisualTestContext) -> Option<(String, String)> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notice = log.read(cx).notices().last()?;
        let detail = notice.detail.clone().unwrap_or_default();
        Some((notice.title.to_string(), detail.to_string()))
    })
}

#[gpui_kit::test]
fn a_schema_is_dumped_as_chosen_and_its_output_is_followed(cx: &mut TestAppContext) {
    let folder = Folder::new("dump-run");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "dump", cx);
    let options = settle(&mut commands, cx).expect("the command line is asked for");
    assert_eq!(options.schemas, ["s"]);
    assert_eq!(
        label("dump-command", cx).as_deref(),
        Some("the command line")
    );

    fill(&folder, cx);
    press("dump-drop-first", cx);
    press("dump-tables", cx);
    press("name-s.t", cx);
    cx.simulate_keystrokes("escape");
    assert!(dialog_open(cx), "escape closes only the list");
    let shown = settle(&mut commands, cx).expect("it follows each change");
    assert!(shown.drop_first && !shown.create_database && !shown.data_only);
    assert_eq!(shown.tables.len(), 1);
    assert_eq!(shown.tables[0].table, "t");

    let (ToolRequest { job, messages }, reply) = run(&mut commands, cx);
    assert_eq!(job, ToolJob::Dump(shown));
    assert_eq!(label("tool-status", cx).as_deref(), Some("Running…"));
    messages.send("reading s.t".into()).expect("it is read");
    reply.send(Ok(ended(0, ""))).expect("it is waited for");
    drop(messages);
    assert_eq!(told(cx), Some(("Dumped s.sql".into(), String::new())));
    assert_eq!(label("tool-status", cx).as_deref(), Some("Done"));
    press("tool-copy", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("the command line\nreading s.t"));
}

#[gpui_kit::test]
fn a_dump_that_fails_tells_why_and_a_stopped_one_is_let_go(cx: &mut TestAppContext) {
    let folder = Folder::new("dump-stop");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "dump", cx);
    fill(&folder, cx);
    settle(&mut commands, cx);
    let (request, reply) = run(&mut commands, cx);
    drop(request);
    let run_failed = ended(1, "reading\npg_dump: error: no\n\n");
    reply.send(Ok(run_failed)).expect("it is waited for");
    let failure = ("Dump failed".into(), "pg_dump: error: no".into());
    assert_eq!(told(cx), Some(failure.clone()));
    assert_eq!(
        label("tool-status", cx).as_deref(),
        Some("Exited with code 1")
    );

    choose(schema_id(), "dump", cx);
    fill(&folder, cx);
    settle(&mut commands, cx);
    let (_request, reply) = run(&mut commands, cx);
    assert!(!reply.is_closed());
    press("tool-stop", cx);
    assert!(reply.is_closed(), "which ends the tool");
    assert_eq!(label("tool-status", cx).as_deref(), Some("Stopped"));
    assert_eq!(told(cx), Some(failure), "nothing more is told");
}

#[gpui_kit::test]
fn only_a_program_and_a_file_that_can_be_used_are_taken(cx: &mut TestAppContext) {
    let folder = Folder::new("dump-paths");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "dump", cx);
    fill(&folder, cx);
    settle(&mut commands, cx);
    assert!(enabled("dump-run", cx));

    type_path("dump-program", Path::new("no-such-tool"), cx);
    settle(&mut commands, cx);
    let missing = label("dump-program-error", cx);
    assert_eq!(missing.as_deref(), Some("Program not found"));
    assert!(!enabled("dump-run", cx));

    fill(&folder, cx);
    std::fs::write(folder.0.join("old.sql"), "").expect("the file is written");
    type_path("dump-path", &folder.0.join("old.sql"), cx);
    settle(&mut commands, cx);
    assert_eq!(label("dump-run", cx).as_deref(), Some("Replace file"));

    press("transfer-cancel", cx);
    assert!(dialog_open(cx), "it asks before losing the changes");
    press("transfer-discard", cx);
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn a_database_is_dumped_whole_from_its_menu_and_the_palette(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    let database = SharedString::from(format!("0{SEP}database"));
    choose(database.clone(), "dump", cx);
    let options = settle(&mut commands, cx).expect("the command line is asked for");
    assert!(options.schemas.is_empty() && options.tables.is_empty());
    assert_eq!(label("dump-schemas", cx).as_deref(), Some("All schemas"));
    assert!(!enabled("dump-tables", cx));
    press("transfer-cancel", cx);
    assert!(!dialog_open(cx), "nothing was changed");

    click(database, cx);
    run_command("Dump", cx);
    let options = settle(&mut commands, cx).expect("the command line is asked for");
    assert!(options.schemas.is_empty());
}

/// The dialog alone, for a source of `engine` with two schemas.
fn dialog(
    engine: Engine,
    cx: &mut TestAppContext,
) -> (Entity<DumpView>, Commands, &mut VisualTestContext) {
    let (source, commands) = Backend::fake_on(engine);
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(cx.new(|_| Empty), window, cx));
    let view = cx.update(|window, cx| {
        let of = DumpOf {
            source,
            schemas: vec!["a".into(), "b".into()],
            schema: Some("a".into()),
        };
        let view = cx.new(|cx| DumpView::new(of, Box::new(|_, _, _, _| {}), window, cx));
        open_dialog("Dump".into(), &view, window, cx);
        view
    });
    (view, commands, cx)
}

#[gpui_kit::test]
fn an_archive_leaves_out_what_only_a_script_takes(cx: &mut TestAppContext) {
    let (view, mut commands, cx) = dialog(Engine::Postgres, cx);
    settle(&mut commands, cx);
    press("dump-drop-first", cx);
    press("dump-create-database", cx);
    let options = settle(&mut commands, cx).expect("it follows each change");
    assert!(options.drop_first && options.create_database);

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.choose_format(DumpFormat::Custom, window, cx);
        });
    });
    let options = settle(&mut commands, cx).expect("it follows each change");
    assert_eq!(options.format, DumpFormat::Custom);
    assert!(options.file.ends_with("a.dump"));
    assert!(!options.drop_first && !options.create_database);
    assert!(!enabled("dump-drop-first", cx) && !enabled("dump-create-database", cx));
}

#[gpui_kit::test]
fn mysql_offers_databases_with_the_tables_of_only_one(cx: &mut TestAppContext) {
    let (view, mut commands, cx) = dialog(Engine::MySql, cx);
    settle(&mut commands, cx);
    let drawn = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    };
    assert!(!drawn("dump-format", cx) && !drawn("dump-data-only", cx));
    let (databases, tables) =
        view.read_with(cx, |view, _| (view.schemas.clone(), view.tables.clone()));
    tables.update(cx, |tables, cx| tables.choose("a.t".into(), true, cx));
    let options = settle(&mut commands, cx).expect("it follows each change");
    assert_eq!(options.tables.len(), 1);

    databases.update(cx, |databases, cx| databases.choose("b".into(), true, cx));
    let options = settle(&mut commands, cx).expect("it follows each change");
    assert_eq!(options.schemas, ["a", "b"]);
    assert!(options.tables.is_empty());
    assert!(!enabled("dump-tables", cx));

    // What the core refuses is said in the place of the command line.
    databases.update(cx, |databases, cx| {
        databases.choose("a".into(), false, cx);
        databases.choose("b".into(), false, cx);
    });
    cx.run_until_parked();
    let asked = std::iter::from_fn(|| commands.try_recv().ok()).filter_map(|command| {
        let Command::Browse(BrowseCommand::ToolCommand(ToolJob::Dump(options), reply)) = command
        else {
            return None;
        };
        Some((options, reply))
    });
    let (options, reply) = asked.last().expect("the command line is asked for");
    assert!(options.schemas.is_empty());
    let refused = reply.send(Err(df_core::CoreError::NoDatabaseChosen));
    refused.expect("the dialog waits");
    let why = label("dump-refusal", cx).expect("it says why");
    assert!(why.starts_with("choose the database to dump"));
    assert!(!enabled("dump-run", cx));
}

/// Names a program that is there and `file` of `folder`, holding `text`.
fn fill_restore(folder: &Folder, file: &str, text: &str, cx: &mut VisualTestContext) {
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    let path = folder.0.join(file);
    std::fs::write(&path, text).expect("the file is written");
    type_path("restore-path", &path, cx);
    let program = std::env::current_exe().expect("the tests are a program");
    type_path("restore-program", &program, cx);
}

#[gpui_kit::test]
fn a_restore_asks_first_and_then_lists_the_source_again(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-run");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "restore", cx);
    assert_eq!(settle_restore(&mut commands, cx).database, "shop");
    assert!(!enabled("restore-run", cx), "no file is chosen");
    assert!(!enabled("restore-drop-first", cx), "a script takes none");

    fill_restore(&folder, "s.dump", "PGDMP and more", cx);
    settle_restore(&mut commands, cx);
    press("restore-drop-first", cx);
    press("restore-single-transaction", cx);
    let shown = settle_restore(&mut commands, cx);
    assert_eq!(shown.format, DumpFormat::Custom, "told by the file");
    assert!(shown.drop_first && shown.single_transaction);

    press("restore-run", cx);
    settle_job(&mut commands, cx);
    assert!(dialog_open(cx) && commands.try_recv().is_err(), "it asks");
    let asked = label("confirm-statement", cx);
    assert_eq!(asked.as_deref(), Some("the command line"));
    press("confirm-run", cx);
    let (ToolRequest { job, messages }, reply) = sent(&mut commands, cx);
    assert_eq!(job, ToolJob::Restore(shown));
    drop(messages);
    reply.send(Ok(ended(0, ""))).expect("it is waited for");
    assert_eq!(told(cx), Some(("Restored s.dump".into(), String::new())));
    assert!(matches!(browse(&mut commands), BrowseCommand::Schemas(_)));
}

#[gpui_kit::test]
fn a_restore_into_production_wants_the_database_typed(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-production");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    label_source(PRODUCTION, cx);
    let database = SharedString::from(format!("0{SEP}database"));
    click(database.clone(), cx);
    run_command("Restore…", cx);
    fill_restore(&folder, "s.sql", "select 1;", cx);
    settle_restore(&mut commands, cx);
    press("restore-run", cx);
    settle_job(&mut commands, cx);
    press("confirm-run", cx);
    assert!(dialog_open(cx) && commands.try_recv().is_err());
    cx.simulate_input("shop");
    press("confirm-run", cx);
    let (ToolRequest { job, .. }, _) = sent(&mut commands, cx);
    assert!(matches!(job, ToolJob::Restore(_)));

    choose(database, "restore", cx);
    settle_restore(&mut commands, cx);
    press("transfer-cancel", cx);
    assert!(!dialog_open(cx), "nothing was changed");
}

/// What the open dialog is called.
fn dialog_title(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let dialogs = window.find_all_by_role(Role::Dialog);
        let title = dialogs.last().and_then(|dialog| dialog.label());
        title.expect("a dialog is open").to_owned()
    })
}

#[gpui_kit::test]
fn a_script_that_connects_is_confirmed_with_the_databases_it_goes_to(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-connect");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    label_source(PRODUCTION, cx);
    let mut asked = |script: &str, cx: &mut VisualTestContext| {
        choose(schema_id(), "restore", cx);
        fill_restore(&folder, "s.sql", script, cx);
        settle_restore(&mut commands, cx);
        press("restore-run", cx);
        settle_job(&mut commands, cx);
    };
    asked("\\connect \"Copy\"\n", cx);
    assert_eq!(dialog_title(cx), "Restore into Copy on fixture?");
    press("confirm-cancel", cx);

    asked("select 1;\n\\connect b\n", cx);
    assert_eq!(dialog_title(cx), "Restore into shop, b on fixture?");
    press("confirm-cancel", cx);

    asked("\\connect a\n\\connect b\n", cx);
    assert_eq!(dialog_title(cx), "Restore into a, b on fixture?");
    for not_the_last in ["shop", "a"] {
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input(not_the_last);
        press("confirm-run", cx);
        assert!(dialog_open(cx), "{not_the_last}");
    }
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("b");
    press("confirm-run", cx);
    let (ToolRequest { job, .. }, _) = sent(&mut commands, cx);
    let ToolJob::Restore(options) = job else {
        panic!("expected a restore, got {job:?}");
    };
    let script = options.script.expect("only what was read is restored");
    assert_eq!(script.databases("shop"), ["a", "b"]);
}

#[gpui_kit::test]
fn a_mysql_script_with_use_is_confirmed_with_the_databases_it_goes_to(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-use");
    let (mut commands, cx) = mysql_tests::open(Engine::MySql, cx);
    let mut asked = |script: &str, cx: &mut VisualTestContext| {
        choose(schema_id(), "restore", cx);
        fill_restore(&folder, "s.sql", script, cx);
        settle_job_on(Engine::MySql, &mut commands, cx);
        press("restore-run", cx);
        settle_job_on(Engine::MySql, &mut commands, cx);
    };
    asked("use `a`;\nuse b;\n", cx);
    assert_eq!(dialog_title(cx), "Restore into a, b on fixture?");
    press("confirm-cancel", cx);

    asked("create database a;\nuse a;\n", cx);
    assert_eq!(dialog_title(cx), "Restore into s, a on fixture?");
}

#[gpui_kit::test]
fn a_script_that_is_refused_keeps_the_dialog(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-refused");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "restore", cx);
    fill_restore(&folder, "s.sql", "\\! id", cx);
    settle_restore(&mut commands, cx);
    press("restore-run", cx);
    assert!(!enabled("restore-run", cx), "it is being read");
    settle_job(&mut commands, cx);
    let why = label("restore-refused", cx).expect("it says why");
    assert!(why.starts_with("line 1: `\\!`"), "{why}");
    assert!(enabled("restore-run", cx), "the file may be mended");
}
