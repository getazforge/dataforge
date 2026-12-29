use std::path::PathBuf;

use df_core::Format;
use df_core::commands::commands;
use df_driver_api::Engine;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{ExplorerPanel, Node};
use crate::backend::BrowseCommand;
use crate::data_sources::tests::label;
use crate::explorer::can_run;
use crate::explorer::tests::{Commands, browse, objects, open_listing, press};
use crate::notifications;
use crate::workspace::event_tests::{PRODUCTION, label_source};

fn table() -> Node {
    Node {
        kind: df_core::ObjectKind::Table,
        schema: "s".into(),
        name: "t".into(),
        routine: None,
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<ExplorerPanel>, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open_listing(objects(), cx);
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer().clone());
    (explorer, commands, cx)
}

fn import(file: &str, explorer: &Entity<ExplorerPanel>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.import_from(PathBuf::from(file), &table(), window, cx);
        });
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
    let (explorer, mut commands, cx) = open(cx);
    explorer.update(cx, |explorer, cx| {
        explorer.export_to(PathBuf::from("t.json"), &table(), Format::Json, cx);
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
    let (explorer, mut commands, cx) = open(cx);
    import("rows.TSV", &explorer, cx);
    let BrowseCommand::Import(sent, reply) = browse(&mut commands) else {
        panic!("expected an import");
    };
    assert_eq!((sent.schema.as_str(), sent.table.as_str()), ("s", "t"));
    assert_eq!(sent.format, Format::Tsv);
    reply.send(Ok(1)).expect("it is waited for");
    assert_eq!(told(cx), Some(("Imported rows.TSV".into(), "1 row".into())));

    import("rows.pdf", &explorer, cx);
    assert!(commands.try_recv().is_err());
    let refused = ("Import failed", "rows.pdf is not CSV, TSV or JSON");
    assert_eq!(told(cx), Some((refused.0.into(), refused.1.into())));
}

#[gpui_kit::test]
fn production_is_asked_about_before_an_import(cx: &mut TestAppContext) {
    let (explorer, mut commands, cx) = open(cx);
    label_source(PRODUCTION, cx);
    import("rows.csv", &explorer, cx);
    assert!(commands.try_recv().is_err());
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("Import rows.csv into s.t")
    );
    press("production-run", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::Import(..)));
}
