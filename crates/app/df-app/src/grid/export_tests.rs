//! Exports and counts: listed while they run, stopped from there, and what is told at
//! their end.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use df_core::{CoreError, Format};
use gpui_kit::{Context, Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot::Sender;

use super::GridPanel;
use super::copy_tests::{self, build};
use super::tests::{Commands, click, open, sent, shown};
use crate::backend::{Backend, BrowseCommand, Export};
use crate::data_transfer::Destination;
use crate::notifications::{self, Level};
use crate::tasks::tasks;

fn start(panel: &mut GridPanel, path: PathBuf, cx: &mut Context<GridPanel>) {
    let source = panel.table.read(cx).delegate().exported();
    let source = source.expect("there are rows");
    panel.export_to(source, Format::Csv, Destination::File(path), cx);
}

fn export(
    panel: &Entity<GridPanel>,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (Export, Sender<Result<u64, CoreError>>) {
    panel.update(cx, |panel, cx| {
        start(panel, PathBuf::from("orders.csv"), cx);
    });
    let BrowseCommand::Export(export, reply) = sent(commands) else {
        panic!("expected an export");
    };
    (export, reply)
}

fn running(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let tasks = tasks(cx);
        let running = tasks.read(cx).running();
        running.map(|task| task.title.to_string()).collect()
    })
}

/// Stops the oldest task from the list.
fn stop(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        let task = tasks(cx).read(cx).running().next().cloned();
        task.expect("a task runs").stop(cx);
    });
    cx.run_until_parked();
}

fn notices(cx: &mut VisualTestContext) -> Vec<(Level, String, String)> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        notices
            .map(|notice| {
                let detail = notice.detail.clone().unwrap_or_default();
                (notice.level, notice.title.to_string(), detail.to_string())
            })
            .collect()
    })
}

#[gpui_kit::test]
fn an_export_is_listed_until_a_notice_says_it_is_done(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    let (export, reply) = export(&panel, &mut commands, cx);
    assert_eq!(export.rows.table, "t");
    assert_eq!(export.path, PathBuf::from("orders.csv"));
    assert_eq!(running(cx), ["Export orders.csv"]);
    assert!(notices(cx).is_empty());
    reply.send(Ok(1_234_567)).expect("the grid waits");

    let done = (
        Level::Success,
        "Exported orders.csv".to_owned(),
        "1,234,567 rows".to_owned(),
    );
    assert_eq!(notices(cx), [done]);
    assert!(running(cx).is_empty());
    assert!(shown("export-rows", cx));
}

#[gpui_kit::test]
fn a_failed_export_says_why(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    let (_, reply) = export(&panel, &mut commands, cx);
    let full = CoreError::UnexpectedResult("disk full".into());
    let why = full.to_string();
    reply.send(Err(full)).expect("the grid waits");

    assert_eq!(
        notices(cx),
        [(Level::Error, "Export failed".to_owned(), why)]
    );
    assert!(running(cx).is_empty());
}

#[gpui_kit::test]
fn an_export_stopped_from_the_toolbar_or_the_list_says_nothing(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let from_toolbar = |cx: &mut VisualTestContext| click("stop-export", cx);

    for stop in [from_toolbar, stop] {
        let (export, reply) = export(&panel, &mut commands, cx);
        stop(cx);
        assert!(export.cancel.load(Ordering::Relaxed));
        // Listed until it has ended.
        assert_eq!(running(cx).len(), 1);
        reply
            .send(Err(CoreError::ExportCancelled))
            .expect("the grid waits");

        assert!(running(cx).is_empty());
        assert!(notices(cx).is_empty());
        assert!(shown("export-rows", cx));
    }
}

/// A console's result, exported to a file of its own in the temporary folder.
fn result(name: &str, cx: &mut TestAppContext) -> (PathBuf, Entity<GridPanel>) {
    let path = std::env::temp_dir().join(format!("df-app-{name}-{}.csv", std::process::id()));
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    panel.update(cx, |panel, cx| {
        panel.show_result(&copy_tests::rows(), cx);
        start(panel, path.clone(), cx);
    });
    (path, panel)
}

#[gpui_kit::test]
fn a_result_is_written_whole(cx: &mut TestAppContext) {
    let (path, _panel) = result("whole", cx);
    cx.run_until_parked();

    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");
    assert_eq!(text, "id,name\n1,\"say \"\"hi\"\", ñ\"\n2,\n");
}

#[gpui_kit::test]
fn a_stopped_result_leaves_no_file(cx: &mut TestAppContext) {
    let (path, panel) = result("stopped", cx);
    panel.read_with(cx, |panel, cx| {
        panel.table.read(cx).delegate().stop_export()
    });
    cx.run_until_parked();

    assert!(!path.exists());
}

#[gpui_kit::test]
fn a_count_is_listed_and_stopped_from_there(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(cx);
    click("count-rows", cx);
    let BrowseCommand::CountRows(reply) = sent(&mut commands) else {
        panic!("expected a count");
    };
    assert_eq!(running(cx), ["Count rows"]);

    stop(cx);
    assert!(matches!(sent(&mut commands), BrowseCommand::StopCount));
    reply.send(Ok(3)).expect("the grid waits");

    assert!(running(cx).is_empty());
}
