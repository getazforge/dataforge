mod app_commands;
mod commands;
mod objects;
mod opening;

use df_core::CoreError;
use df_core::keymap::{Action, Keymap};
use df_driver_api::{RoutineEntry, RoutineKind, SchemaObjects, TableEntry};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Role, TestAppContext, VisualTestContext};

use tokio::sync::oneshot;

use super::keys::keystrokes;
use crate::backend::{Backend, BrowseCommand};
use crate::explorer::tests::{Commands, SEP, browse, click};
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

/// A window whose explorer has listed the schema `sales` with `objects`, expanded, and
/// the schema `other`, closed and empty.
pub(super) fn open_listing(
    objects: SchemaObjects,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, commands, other, cx) = open_while_listing(objects, cx);
    let nothing = SchemaObjects::default();
    other.send(Ok(nothing)).expect("the panel waits");
    cx.run_until_parked();
    (workspace, commands, cx)
}

/// What the answer for a schema's objects is sent to.
type Listing = oneshot::Sender<Result<SchemaObjects, CoreError>>;

/// [`open_listing`] before `other` is answered.
pub(super) fn open_while_listing(
    objects: SchemaObjects,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, Listing, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply
        .send(Ok(vec!["sales".into(), "other".into()]))
        .expect("the panel waits");
    cx.run_until_parked();
    click(format!("0{SEP}s{SEP}sales").into(), cx);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects)).expect("the panel waits");
    cx.run_until_parked();
    // Nobody has expanded it.
    let BrowseCommand::Schema(_, other) = browse(&mut commands) else {
        panic!("expected the other schema's objects");
    };
    (workspace, commands, other, cx)
}

pub(crate) fn open(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    open_listing(sales(), cx)
}

pub(super) fn sales() -> SchemaObjects {
    SchemaObjects {
        tables: vec![table("customers"), table("orders")],
        views: vec!["open_orders".into()],
        routines: vec![RoutineEntry {
            name: "order_total".into(),
            kind: RoutineKind::Function,
            arguments: String::new(),
        }],
        ..SchemaObjects::default()
    }
}

pub(super) fn table(name: &str) -> TableEntry {
    TableEntry {
        name: name.into(),
        ..TableEntry::default()
    }
}

/// Expands the tables folder and selects `orders`, which also opens its data.
pub(crate) fn select_orders(commands: &mut Commands, cx: &mut VisualTestContext) {
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    click(format!("0{SEP}t{SEP}sales{SEP}orders").into(), cx);
    assert!(matches!(browse(commands), BrowseCommand::OpenTable(..)));
}

pub(crate) fn chord(action: Action) -> String {
    keystrokes(
        Keymap::base()
            .shortcut(action)
            .expect("the action has a chord"),
    )
}

pub(crate) fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

pub(crate) fn type_in(text: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

/// Opens the commands, types `query` and runs the first match.
pub(crate) fn run_command(query: &str, cx: &mut VisualTestContext) {
    keys(&chord(Action::FindAction), cx);
    type_in(query, cx);
    keys("enter", cx);
}

/// Opens the commands, types `title` and returns whether its row, the first, is
/// enabled.
pub(crate) fn command_enabled(title: &str, cx: &mut VisualTestContext) -> bool {
    keys(&chord(Action::FindAction), cx);
    type_in(title, cx);
    let row = drawn_rows(cx).into_iter().next().expect("a match");
    assert_eq!(row.label, title);
    keys("escape", cx);
    row.enabled
}

pub(super) struct Row {
    pub(super) label: String,
    pub(super) enabled: bool,
    highlighted: bool,
}

/// The rows drawn in the palette, top to bottom. Draws only: nothing else runs first.
pub(super) fn drawn_rows(cx: &mut VisualTestContext) -> Vec<Row> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::ListBoxOption)
            .iter()
            .map(|row| Row {
                label: row.label().expect("a row is named").to_owned(),
                enabled: row.disabled() != Some(true),
                highlighted: row.selected() == Some(true),
            })
            .collect()
    })
}

pub(crate) fn labels(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    drawn_rows(cx).into_iter().map(|row| row.label).collect()
}

pub(super) fn highlighted(cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    let rows = drawn_rows(cx);
    rows.into_iter()
        .find(|row| row.highlighted)
        .map(|row| row.label)
}
