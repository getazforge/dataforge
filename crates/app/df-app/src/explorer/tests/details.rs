//! A table's columns, keys and indexes in the tree.

use df_driver_api::{ColumnInfo, TableDetails};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, SharedString, TestAppContext, VisualTestContext, point, px};

use super::{SEP, browse, click, objects, open, press, table_id};
use crate::backend::BrowseCommand;

/// Clicks the chevron of `node`, which is left of its icon.
pub(in crate::explorer) fn toggle(node: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let name = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(node).bounds()
    });
    let chevron = point(name.left() - px(30.), name.center().y);
    cx.simulate_click(chevron, Modifiers::none());
    cx.run_until_parked();
}

fn columns_id() -> SharedString {
    format!("d{SEP}s{SEP}t{SEP}columns").into()
}

fn shows(id: SharedString, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn details() -> TableDetails {
    TableDetails {
        columns: vec![ColumnInfo {
            name: "id".into(),
            type_name: "bigint".into(),
            nullable: false,
            enum_labels: Vec::new(),
        }],
        ..TableDetails::default()
    }
}

#[gpui_kit::test]
fn a_chevron_lists_the_table_once_and_a_click_opens_it(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    toggle(table_id(), cx);
    let BrowseCommand::TableDetails(schema, table, reply) = browse(&mut commands) else {
        panic!("expected the table's details");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
    assert!(commands.try_recv().is_err(), "its data is not opened");
    reply.send(Ok(details())).expect("the panel waits");
    assert!(shows(columns_id(), cx));

    toggle(table_id(), cx);
    assert!(!shows(columns_id(), cx));
    toggle(table_id(), cx);
    assert!(shows(columns_id(), cx));
    assert!(commands.try_recv().is_err(), "it was already listed");

    click(table_id(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(schema, table, _) if schema == "s" && table == "t"
    ));
    assert!(shows(columns_id(), cx), "opening does not close the node");
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer().clone());
    let selected = |cx: &mut VisualTestContext| {
        explorer.read_with(cx, |explorer, cx| {
            explorer.selected_node(cx).map(|node| node.name.clone())
        })
    };
    assert_eq!(selected(cx).as_deref(), Some("t"));

    // A column is not an object the commands could act on.
    click(columns_id(), cx);
    click(format!("d{SEP}s{SEP}t{SEP}columns{SEP}id").into(), cx);
    assert_eq!(selected(cx), None);
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn the_keyboard_expands_a_table_without_opening_it(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click(table_id(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));

    cx.simulate_keystrokes("right");
    cx.run_until_parked();

    let BrowseCommand::TableDetails(_, _, reply) = browse(&mut commands) else {
        panic!("expected the table's details");
    };
    reply.send(Ok(details())).expect("the panel waits");
    assert!(shows(columns_id(), cx));
    cx.simulate_keystrokes("left");
    assert!(!shows(columns_id(), cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn a_refresh_reads_an_open_table_again(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    toggle(table_id(), cx);
    let BrowseCommand::TableDetails(_, _, reply) = browse(&mut commands) else {
        panic!("expected the table's details");
    };
    reply.send(Ok(details())).expect("the panel waits");
    cx.run_until_parked();

    press("explorer-refresh", cx);

    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["s".into()])).expect("the panel waits");
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects())).expect("the panel waits");
    cx.run_until_parked();
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::TableDetails(_, table, _) if table == "t"
    ));
}
