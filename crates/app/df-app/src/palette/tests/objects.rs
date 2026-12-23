use df_core::keymap::Action;
use df_driver_api::SchemaObjects;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{SharedString, TestAppContext};

use super::{chord, drawn_rows, keys, labels, open, open_listing, table, type_in};
use crate::backend::BrowseCommand;
use crate::explorer::tests::{SEP, browse, click, dialog_open};

#[gpui_kit::test]
fn find_object_opens_with_the_prefix_typed_and_takes_the_rest(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    keys(&chord(Action::FindObject), cx);
    assert!(dialog_open(cx));
    assert!(labels(cx).is_empty());
    type_in("ord", cx);

    assert_eq!(
        labels(cx),
        [
            "orders, sales, table",
            "order_total, sales, routine",
            "open_orders, sales, view"
        ]
    );
}

#[gpui_kit::test]
fn only_listed_schemas_are_searched_and_nothing_is_sent(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    keys(&chord(Action::FindAction), cx);
    type_in("@hidden", cx);
    assert!(labels(cx).is_empty());
    keys("escape", cx);
    assert!(commands.try_recv().is_err());

    // Listed while the palette is closed, the schema is found the next time.
    click(format!("s{SEP}hidden").into(), cx);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    keys(&chord(Action::FindObject), cx);
    type_in("ord", cx);
    assert!(!labels(cx).iter().any(|row| row.contains("hidden")));
    // And while it is open, at once.
    let objects = SchemaObjects {
        tables: vec![table("ordinals")],
        ..SchemaObjects::default()
    };
    reply.send(Ok(objects)).expect("the panel waits");
    assert!(labels(cx).contains(&"ordinals, hidden, table".to_owned()));
}

#[gpui_kit::test]
fn enter_reveals_the_object_in_a_closed_explorer(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click("toggle-explorer".into(), cx);

    keys(&chord(Action::FindObject), cx);
    type_in("orders", cx);
    keys("enter", cx);

    assert!(!dialog_open(cx));
    assert!(commands.try_recv().is_err(), "nothing is opened or listed");
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer().clone());
    let selected = explorer.read_with(cx, |explorer, cx| explorer.selected_node(cx).cloned());
    assert_eq!(selected.expect("a selection").name, "orders");
    // Its row is drawn, so its schema and folder are expanded and the dock is open.
    let row = cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(SharedString::from(format!("t{SEP}sales{SEP}orders")))
    });
    assert!(row.is_some());
}

#[gpui_kit::test]
fn ctrl_enter_opens_the_data_of_a_relation(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    keys(&chord(Action::FindObject), cx);
    // A routine holds no rows, so the palette stays.
    type_in("order_total", cx);
    keys("secondary-enter", cx);
    assert!(dialog_open(cx));
    assert!(commands.try_recv().is_err());
    keys("escape", cx);

    keys(&chord(Action::FindObject), cx);
    type_in("open_", cx);
    keys("secondary-enter", cx);

    assert!(!dialog_open(cx));
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(schema, view, _) if schema == "sales" && view == "open_orders"
    ));
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    assert!(output.read_with(cx, |output, _| output.table_selected()));
}

/// DG-INF-001: the results are ready within the frame of the keystroke, so nothing
/// waits for a task or a channel.
#[gpui_kit::test]
fn typing_over_100k_objects_filters_on_the_same_update(cx: &mut TestAppContext) {
    let objects = SchemaObjects {
        // The schema itself is the 100 000th object.
        tables: (1..100_000)
            .map(|i| table(&format!("synthetic_table_{i:05}")))
            .collect(),
        ..SchemaObjects::default()
    };
    let (_, _commands, cx) = open_listing(objects, cx);
    keys(&chord(Action::FindObject), cx);
    drawn_rows(cx);

    cx.update(|window, cx| window.input("99999", cx));

    let drawn: Vec<String> = drawn_rows(cx).into_iter().map(|row| row.label).collect();
    assert_eq!(drawn, ["synthetic_table_99999, sales, table"]);
}
