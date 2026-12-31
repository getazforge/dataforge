use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::CoreError;
use df_core::transfer::{CopyMode, CopyPlan, TableId};
use df_driver_api::{Column, ColumnInfo, Engine, RowSet, TableDetails};
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};

use super::copy_dialog::{CopyView, Mode};
use super::{ResultSide, TableAt, compare_loaded, confirm_copy};
use crate::backend::BrowseCommand;
use crate::data_sources::tests::label;
use crate::explorer::tests::{Commands, browse, objects, open_listing, press};
use crate::notifications;
use crate::transfer::{self, Transfer};
use crate::workspace::Workspace;
use crate::workspace::event_tests::{PRODUCTION, label_source};

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    open_listing(objects(), cx)
}

fn table_of(workspace: &Entity<Workspace>, name: &str, cx: &mut VisualTestContext) -> TableAt {
    let source = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).current(cx)
    });
    TableAt {
        source,
        table: TableId {
            schema: "s".into(),
            table: name.into(),
        },
    }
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

#[gpui_kit::test]
fn replacing_takes_the_target_s_name_and_nothing_copies_onto_itself(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let from = table_of(&workspace, "t", cx);
    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    let view = cx.update(|window, cx| {
        cx.new(|cx| CopyView::new(from, sources, Box::new(|_, _, _, _, _| {}), window, cx))
    });
    cx.run_until_parked();
    let BrowseCommand::Schemas(schemas) = browse(&mut commands) else {
        panic!("expected the target's schemas");
    };
    schemas
        .send(Ok(vec!["s".into()]))
        .expect("it is waited for");
    let BrowseCommand::TableDetails(_, _, details) = browse(&mut commands) else {
        panic!("expected the columns");
    };
    let column = ColumnInfo {
        name: "id".into(),
        type_name: "integer".into(),
        nullable: false,
        enum_labels: Vec::new(),
    };
    let described = TableDetails {
        columns: vec![column],
        ..TableDetails::default()
    };
    details.send(Ok(described)).expect("it is waited for");
    cx.run_until_parked();

    let planned = |cx: &mut VisualTestContext| {
        let plan = view.read_with(cx, |view, cx| view.plan(cx));
        plan.map(|(_, plan)| plan.mode)
    };
    assert_eq!(planned(cx), None, "the table itself");

    cx.update(|window, cx| {
        let name = view.read(cx).target.read(cx).name.clone();
        name.update(cx, |name, cx| name.set_value("u", window, cx));
    });
    cx.run_until_parked();
    assert_eq!(planned(cx), Some(CopyMode::Create));

    view.update(cx, |view, cx| view.set_mode(Mode::Replace, cx));
    assert_eq!(planned(cx), None, "not named yet");
    cx.update(|window, cx| {
        let typed = view.read(cx).typed.input().clone();
        typed.update(cx, |typed, cx| typed.set_value("s.u", window, cx));
    });
    cx.run_until_parked();
    let confirmed = "s.u".to_owned();
    assert_eq!(planned(cx), Some(CopyMode::Replace { confirmed }));
}

#[gpui_kit::test]
fn production_is_asked_about_before_a_copy_reads_anything(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let from = table_of(&workspace, "t", cx);
    let to = table_of(&workspace, "u", cx);
    label_source(PRODUCTION, cx);
    let plan = CopyPlan {
        source: from.table.clone(),
        target: to.table.clone(),
        same_database: true,
        columns: Vec::new(),
        mode: CopyMode::Append,
    };
    cx.update(|window, cx| {
        let copied: super::Copied = Rc::new(|_, _, _| {});
        confirm_copy(from, to, plan, copied, window, cx);
    });
    cx.run_until_parked();
    assert!(commands.try_recv().is_err());
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("Copy s.t [fixture] into s.u [fixture]")
    );

    press("production-run", cx);
    let BrowseCommand::LendSession(reply) = browse(&mut commands) else {
        panic!("expected the source's session");
    };
    let refused = CoreError::TableNotFound("s.t".into());
    reply.send(Err(refused)).expect("it is waited for");
    let failed = ("Copy failed".into(), "table s.t was not found".into());
    assert_eq!(told(cx), Some(failed));
}

#[gpui_kit::test]
fn a_copy_says_how_many_rows_it_stored_also_when_it_is_stopped(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    let follow = |cancelled, rows: Result<u64, String>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let cancel = Arc::new(AtomicBool::new(cancelled));
            let rows = async move { rows };
            transfer::follow(Transfer::Copy, "t".into(), cancel, rows, cx).detach();
        });
        told(cx)
    };
    let done = ("Copied t".into(), "1,234 rows".into());
    assert_eq!(follow(false, Ok(1234), cx), Some(done));
    let stopped = ("Copy of t cancelled".into(), "0 rows".into());
    let cancelled = CoreError::CopyCancelled.to_string();
    assert_eq!(follow(true, Err(cancelled), cx), Some(stopped));
    let unsure = ("Copy failed".into(), "connection lost".into());
    assert_eq!(
        follow(true, Err("connection lost".into()), cx),
        Some(unsure)
    );
}

#[gpui_kit::test]
fn two_results_are_compared_by_the_first_column_they_share(cx: &mut TestAppContext) {
    let (workspace, _, cx) = open(cx);
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    let side = |title: &str, rows: &[[&str; 2]]| ResultSide {
        title: title.into(),
        engine: Engine::Postgres,
        rows: RowSet {
            columns: ["id", "name"]
                .map(|name| Column {
                    name: name.into(),
                    type_name: "text".into(),
                })
                .into(),
            rows: rows
                .iter()
                .map(|row| row.map(|v| Some(v.to_owned())).to_vec())
                .collect(),
            has_more: false,
        },
    };
    let left = side("Result 1", &[["1", "one"], ["2", "two"]]);
    let right = side("Result 2", &[["1", "uno"], ["3", "three"]]);
    cx.update(|window, cx| compare_loaded(left, right, output, window, cx));
    press("compare-run", cx);

    assert_eq!(
        label("diff-summary", cx).as_deref(),
        Some("1 added · 1 removed · 1 changed · 0 same")
    );
}
