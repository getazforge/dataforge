use df_core::usages::{Usage, Usages};
use df_core::{ObjectKind, ObjectPath};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Role, TestAppContext, VisualTestContext};

use crate::backend::BrowseCommand;
use crate::explorer::tests::{SEP, browse, choose, click, dialog_open, label};
use crate::palette::tests::{keys, open};
use crate::workspace::tests::write;

const SQL: &str = "select 1;\nselect id from sales.orders o;";

/// The rows of the list, with their detail.
fn listed(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let rows = window.find_all_by_role(Role::ListBoxOption);
        rows.iter()
            .filter_map(|row| row.label().map(str::to_owned))
            .collect()
    })
}

#[gpui_kit::test]
fn an_object_is_looked_for_in_the_catalog_and_the_consoles(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    write(&workspace, SQL, cx);
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    choose(
        format!("0{SEP}t{SEP}sales{SEP}orders").into(),
        "find_usages",
        cx,
    );

    let BrowseCommand::Usages(target, schemas, reply) = browse(&mut commands) else {
        panic!("expected the usages");
    };
    assert_eq!(target.name, "orders");
    assert_eq!(schemas.len(), 2);
    let view = ObjectPath {
        kind: ObjectKind::View,
        name: "open_orders".into(),
        ..target
    };
    let usage = Usage {
        by: view,
        foreign_key: None,
    };
    let usages = Usages {
        found: vec![usage],
        unread: Vec::new(),
    };
    reply.send(Ok(usages)).expect("the popup waits");
    assert_eq!(
        listed(cx),
        [
            "sales.open_orders, view",
            "select id from sales.orders o;, Console 1:2"
        ]
    );

    keys("down enter", cx);
    assert!(!dialog_open(cx));
    let selected = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let editor = console.expect("a console").read(cx).editor().read(cx);
        editor.selected_value().to_string()
    });
    assert_eq!(selected, "orders");

    // On an object's name, the console lists them too.
    keys("alt-f7", cx);
    let BrowseCommand::Usages(target, _, reply) = browse(&mut commands) else {
        panic!("expected the usages");
    };
    assert_eq!(target.name, "orders");
    reply.send(Ok(Usages::default())).expect("the popup waits");
    keys("x x x", cx);
    assert_eq!(label("usages-empty", cx).as_deref(), Some("No usages"));
}

#[gpui_kit::test]
fn closing_the_list_ends_the_search(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    choose(
        format!("0{SEP}t{SEP}sales{SEP}orders").into(),
        "find_usages",
        cx,
    );
    let _reply = browse(&mut commands);
    keys("escape", cx);
    assert!(!dialog_open(cx));
    assert!(matches!(browse(&mut commands), BrowseCommand::StopSearch));
}
