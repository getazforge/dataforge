use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use df_core::commands::commands;
use df_core::import::{ProposedColumn, Sample, SqlType};
use df_core::{CoreError, Format};
use df_driver_api::{ColumnInfo, Engine, TableDetails};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::import_dialog::ImportView;
use super::{ImportInto, Node, open_import};
use crate::backend::{Backend, BrowseCommand, Import, SourceKey, TableRows};
use crate::data_sources::tests::label;
use crate::data_transfer::{Destination, ExportSource, start_export};
use crate::explorer::actions::can_run;
use crate::explorer::tests::{Commands, browse, dialog_open, objects, open_listing, press};
use crate::notifications;
use crate::workspace::event_tests::{PRODUCTION, label_source};
use crate::{tasks, transfer};

fn table() -> Node {
    Node {
        source: SourceKey::default(),
        kind: df_core::ObjectKind::Table,
        schema: "s".into(),
        name: "t".into(),
        routine: None,
    }
}

/// The source of the table, and what is asked of it.
fn open(cx: &mut TestAppContext) -> (Backend, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open_listing(objects(), cx);
    let source = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).current(cx)
    });
    (source, commands, cx)
}

/// Opens the dialog for `file` into `s.t (id, name)`, and answers with these first rows.
fn choose(
    file: &str,
    sample: Sample,
    source: &Backend,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> Entity<ImportView> {
    let into = ImportInto {
        source: source.clone(),
        schema: "s".into(),
        table: Some("t".into()),
    };
    let created = Rc::new(|_, _, _: &mut _| panic!("no table is created"));
    let view = cx.update(|window, cx| open_import(PathBuf::from(file), into, created, window, cx));
    describe(sample, commands, cx);
    view
}

/// Answers what the dialog reads when it opens: the table's columns, `id` and `name`, and
/// these first rows of the file.
pub(crate) fn describe(sample: Sample, commands: &mut Commands, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let BrowseCommand::TableDetails(_, _, reply) = browse(commands) else {
        panic!("expected the table's columns");
    };
    let column = |name: &str| ColumnInfo {
        name: name.into(),
        type_name: "text".into(),
        nullable: true,
        enum_labels: Vec::new(),
    };
    let details = TableDetails {
        columns: vec![column("id"), column("name")],
        ..TableDetails::default()
    };
    reply.send(Ok(details)).expect("the dialog waits");
    show(sample, commands, cx);
}

/// Answers the first rows the dialog asks for, and returns how it reads the file.
pub(super) fn show(
    sample: Sample,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (Format, bool) {
    cx.run_until_parked();
    let BrowseCommand::SampleFile(_, format, header, reply) = browse(commands) else {
        panic!("expected the file's first rows");
    };
    reply.send(Ok(sample)).expect("the dialog waits");
    cx.run_until_parked();
    (format, header)
}

pub(crate) fn sample(columns: &[&str]) -> Sample {
    let row = columns.iter().map(|name| Some(format!("a {name}\nb")));
    Sample {
        rows: vec![row.collect(), vec![None; columns.len()]],
        columns: columns
            .iter()
            .map(|&name| ProposedColumn {
                name: name.to_owned(),
                sql_type: SqlType::Text,
            })
            .collect(),
    }
}

fn targets(columns: &[Option<&str>]) -> Vec<Option<String>> {
    columns.iter().map(|c| c.map(str::to_owned)).collect()
}

/// The import sent to run, which finds its table, and the sender of its result.
pub(super) fn begin(
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (Import, oneshot::Sender<Result<u64, CoreError>>) {
    let BrowseCommand::Import(mut sent, reply) = browse(commands) else {
        panic!("expected an import");
    };
    assert!(dialog_open(cx), "its table may be refused yet");
    let started = std::mem::replace(&mut sent.started, oneshot::channel().0);
    started.send(Ok(())).expect("the dialog waits");
    assert!(!dialog_open(cx));
    (sent, reply)
}

/// The title and detail of the last notice.
pub(super) fn told(cx: &mut VisualTestContext) -> Option<(String, String)> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notice = log.read(cx).notices().last()?;
        let detail = notice.detail.clone().unwrap_or_default();
        Some((notice.title.to_string(), detail.to_string()))
    })
}

#[test]
fn a_table_is_exported_and_imported_where_the_core_can() {
    let runs = |id: &str, engine| {
        let command = commands().iter().find(|command| command.id() == id);
        can_run(command.expect("it is registered"), &table(), engine)
    };
    for (engine, exports, imports) in [
        (Engine::Postgres, true, true),
        (Engine::Sqlite, true, true),
        (Engine::SqlServer, true, true),
        (Engine::MySql, true, false),
        (Engine::MariaDb, true, false),
        (Engine::MongoDb, false, false),
    ] {
        assert_eq!(runs("export", engine), exports, "{engine}");
        assert_eq!(runs("import", engine), imports, "{engine}");
    }
}

#[gpui_kit::test]
fn an_export_writes_the_whole_table_and_says_how_many_rows(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    cx.update(|_, cx| {
        let rows = TableRows {
            schema: "s".into(),
            table: "t".into(),
            ..TableRows::default()
        };
        let to = Destination::File(PathBuf::from("t.json"));
        start_export(ExportSource::Table(source, rows), Format::Json, to, cx)
            .done
            .detach();
    });
    let BrowseCommand::Export(export, reply) = browse(&mut commands) else {
        panic!("expected an export");
    };
    assert_eq!(
        (export.rows.schema.as_str(), export.rows.table.as_str()),
        ("s", "t")
    );
    assert_eq!(export.format, Format::Json);
    assert!(export.rows.filter.is_empty());
    reply.send(Ok(2)).expect("it is waited for");
    assert_eq!(told(cx), Some(("Exported t.json".into(), "2 rows".into())));
}

#[gpui_kit::test]
fn an_import_pairs_the_columns_by_name_and_says_how_many_rows(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    let first = sample(&["NAME", "other", "id"]);
    let view = choose("rows.TSV", first, &source, &mut commands, cx);
    let columns = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.reading(cx).map(|reading| reading.columns)
        })
    };
    assert_eq!(
        columns(cx),
        Some(targets(&[Some("name"), None, Some("id")]))
    );

    // A column of the table takes one of the file's.
    view.update(cx, |view, cx| view.choose_target(1, Some("id".into()), cx));
    assert_eq!(
        columns(cx),
        Some(targets(&[Some("name"), Some("id"), None]))
    );

    press("import-run", cx);
    let (sent, reply) = begin(&mut commands, cx);
    assert_eq!(
        (sent.table.schema.as_str(), sent.table.table.as_str()),
        ("s", "t")
    );
    assert_eq!((sent.format, sent.header), (Format::Tsv, true));
    assert_eq!(sent.columns, targets(&[Some("name"), Some("id"), None]));
    reply.send(Ok(1)).expect("it is waited for");
    assert_eq!(told(cx), Some(("Imported rows.TSV".into(), "1 row".into())));
}

#[gpui_kit::test]
fn the_file_is_read_again_for_another_format_or_header(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    let view = choose("rows.txt", sample(&["id;name"]), &source, &mut commands, cx);
    let columns = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.reading(cx).map(|reading| reading.columns)
        })
    };
    // Nothing to import yet.
    assert_eq!(columns(cx), None);
    press("import-run", cx);
    assert!(dialog_open(cx) && commands.try_recv().is_err());

    press("import-header", cx);
    let read = show(sample(&["column1"]), &mut commands, cx);
    assert_eq!(read, (Format::Csv, false));
    // By position, as nothing is named.
    assert_eq!(columns(cx), Some(targets(&[Some("id")])));

    let formats = cx.update(|_, cx| transfer::readable_formats(cx));
    let semicolon = formats
        .into_iter()
        .find(|(name, _)| name == "Semicolon-separated");
    let (_, semicolon) = semicolon.expect("the settings have it");
    let chosen = semicolon.clone();
    view.update_in(cx, |view, window, cx| {
        view.choose_format(chosen, window, cx);
    });
    let (read, _) = show(sample(&["id", "name"]), &mut commands, cx);
    assert_eq!(read, semicolon);
    assert_eq!(columns(cx), Some(targets(&[Some("id"), Some("name")])));
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_says_so_in_the_dialog(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    let view = choose("rows.csv", sample(&["id"]), &source, &mut commands, cx);
    view.update_in(cx, |view, window, cx| {
        view.choose_format(Format::Json, window, cx);
    });
    let BrowseCommand::SampleFile(.., reply) = browse(&mut commands) else {
        panic!("expected the file's first rows");
    };
    let error = CoreError::MalformedFile {
        line: 1,
        reason: "expected value".into(),
    };
    assert!(reply.send(Err(error)).is_ok(), "the dialog waits");
    assert_eq!(
        label("import-error", cx).as_deref(),
        Some("line 1: expected value")
    );
    press("import-run", cx);
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn a_cancelled_import_says_that_nothing_was_stored(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    choose("rows.csv", sample(&["id"]), &source, &mut commands, cx);
    press("import-run", cx);
    let (sent, reply) = begin(&mut commands, cx);
    cx.update(|_, cx| {
        let running = tasks::tasks(cx).read(cx).running().next().cloned();
        let running = running.expect("it is listed");
        assert_eq!(running.title, "Import rows.csv");
        running.stop(cx);
    });
    assert!(sent.cancel.load(Ordering::Relaxed));
    let cancelled = reply.send(Err(CoreError::ImportCancelled));
    assert!(cancelled.is_ok(), "it is waited for");
    let title = "Import of rows.csv cancelled";
    assert_eq!(told(cx), Some((title.into(), "0 rows".into())));
}

#[gpui_kit::test]
fn production_is_asked_about_before_an_import(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    label_source(PRODUCTION, cx);
    choose("rows.csv", sample(&["id"]), &source, &mut commands, cx);
    press("import-run", cx);
    assert!(commands.try_recv().is_err());
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("Import rows.csv into s.t")
    );
    press("production-run", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::Import(..)));
}

#[test]
fn a_table_of_an_engine_with_tables_is_copied_and_compared() {
    for id in ["copy_table", "compare_data"] {
        let command = commands().iter().find(|command| command.id() == id);
        let command = command.expect("it is registered");
        for engine in [
            Engine::Postgres,
            Engine::MySql,
            Engine::MariaDb,
            Engine::Sqlite,
            Engine::SqlServer,
        ] {
            assert!(can_run(command, &table(), engine), "{id} {engine}");
        }
        assert!(!can_run(command, &table(), Engine::MongoDb), "{id}");
    }
}
