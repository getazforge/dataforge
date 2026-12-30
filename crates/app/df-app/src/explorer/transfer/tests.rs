use std::path::PathBuf;

use df_core::Format;
use df_core::commands::commands;
use df_driver_api::Engine;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{Node, export_to, import_from};
use crate::backend::{Backend, BrowseCommand, SourceKey};
use crate::data_sources::tests::label;
use crate::explorer::actions::can_run;
use crate::explorer::tests::{Commands, browse, objects, open_listing, press};
use crate::notifications;
use crate::workspace::event_tests::{PRODUCTION, label_source};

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

fn import(file: &str, source: &Backend, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        import_from(PathBuf::from(file), &table(), source.clone(), window, cx);
    });
    cx.run_until_parked();
}

/// The title and detail of the last notice.
fn told(cx: &mut VisualTestContext) -> Option<(String, String)> {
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
        export_to(PathBuf::from("t.json"), &table(), &source, Format::Json, cx);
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
fn an_import_reads_the_format_from_the_file_s_name(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    import("rows.TSV", &source, cx);
    let BrowseCommand::Import(sent, reply) = browse(&mut commands) else {
        panic!("expected an import");
    };
    assert_eq!((sent.schema.as_str(), sent.table.as_str()), ("s", "t"));
    assert_eq!(sent.format, Format::Tsv);
    reply.send(Ok(1)).expect("it is waited for");
    assert_eq!(told(cx), Some(("Imported rows.TSV".into(), "1 row".into())));

    import("rows.pdf", &source, cx);
    assert!(commands.try_recv().is_err());
    let refused = ("Import failed", "rows.pdf is not CSV, TSV or JSON");
    assert_eq!(told(cx), Some((refused.0.into(), refused.1.into())));
}

#[gpui_kit::test]
fn production_is_asked_about_before_an_import(cx: &mut TestAppContext) {
    let (source, mut commands, cx) = open(cx);
    label_source(PRODUCTION, cx);
    import("rows.csv", &source, cx);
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
