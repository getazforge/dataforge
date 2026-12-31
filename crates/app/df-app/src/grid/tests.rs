use df_core::CoreError;
use df_core::grid::Window as RowWindow;
use df_driver_api::{Column, RowSet};
use gpui_kit::component::Root;
use gpui_kit::component::table::TableDelegate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{GridPanel, TableName};
use crate::backend::{Backend, BrowseCommand, Command, Page};

/// The core's end of the fake backend.
pub(super) struct Commands {
    pub(super) received: UnboundedReceiver<Command>,
    /// Page reads, held unanswered: a failed read is asked again at once.
    pub(super) pages: Vec<BrowseCommand>,
    /// Which tables point to the open one, asked every time one opens.
    pub(super) referencing: Vec<BrowseCommand>,
}

impl Commands {
    /// The next command the grid sent, other than those held.
    pub(super) fn next(&mut self) -> Option<BrowseCommand> {
        loop {
            match self.received.try_recv().ok()? {
                Command::Browse(read @ BrowseCommand::GotoRow(..)) => self.pages.push(read),
                Command::Browse(read @ BrowseCommand::Referencing(..)) => {
                    self.referencing.push(read);
                }
                Command::Browse(command) => return Some(command),
                _ => {}
            }
        }
    }
}

fn window(values: &[&str], has_more: bool) -> RowWindow {
    RowWindow {
        columns: vec![Column {
            name: "id".into(),
            type_name: "int4".into(),
        }],
        rows: values.iter().map(|v| vec![Some((*v).to_owned())]).collect(),
        first_row: 0,
        has_more,
    }
}

pub(crate) fn page(values: &[&str], has_more: bool) -> Page {
    window(values, has_more).into()
}

/// A table of the schema `s` of the fake backend's source.
pub(super) fn table_named(table: &str) -> TableName {
    TableName {
        source: Backend::disconnected(),
        schema: "s".to_owned(),
        table: table.to_owned(),
    }
}

/// A grid showing `s.t`, whose first page holds 1, 2 and 3 of more rows.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (backend, received) = Backend::fake();
    let mut commands = Commands {
        received,
        pages: Vec::new(),
        referencing: Vec::new(),
    };
    cx.update(gpui_kit::init);
    let mut panel = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| GridPanel::new(backend, window, cx));
        panel = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    let panel = panel.expect("the window builds its view");
    open_table("t", &panel, &mut commands, cx);
    (panel, commands, cx)
}

fn open_table(
    table: &str,
    panel: &Entity<GridPanel>,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    panel.update(cx, |panel, cx| panel.open_table(table_named(table), cx));
    let BrowseCommand::OpenTable(_, _, reply) = sent(commands) else {
        panic!("expected the table to be opened");
    };
    reply
        .send(Ok(page(&["1", "2", "3"], true)))
        .expect("the grid waits");
    cx.run_until_parked();
}

pub(super) fn sent(commands: &mut Commands) -> BrowseCommand {
    commands.next().expect("the grid sent a command")
}

pub(super) fn click(id: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

pub(super) fn type_into(id: &'static str, text: &str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.simulate_input(text);
}

pub(super) fn enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// The accessible label of the element, if it is on screen.
pub(super) fn label(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id)?.label().map(str::to_owned)
    })
}

pub(super) fn shown(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

pub(super) fn rows(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let state = panel.table.read(cx);
        let delegate = state.delegate();
        (0..delegate.rows_count(cx))
            .map(|row| delegate.cell_text(row, 0, cx))
            .collect()
    })
}

pub(super) fn typed(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> (String, String) {
    panel.read_with(cx, |panel, cx| {
        let (filter, order) = panel.fields.clauses(cx);
        (filter.to_string(), order.to_string())
    })
}

/// Sends the WHERE and ORDER BY of the next apply back, with its reply.
fn applied(
    commands: &mut Commands,
) -> (
    (String, String),
    tokio::sync::oneshot::Sender<Result<Page, CoreError>>,
) {
    let BrowseCommand::ApplyFilter(filter, order, reply) = sent(commands) else {
        panic!("expected the filter to be applied");
    };
    ((filter, order), reply)
}

pub(super) fn count(commands: &mut Commands, total: u64) {
    let BrowseCommand::CountRows(reply) = sent(commands) else {
        panic!("expected a count");
    };
    reply.send(Ok(total)).expect("the grid waits");
}

#[gpui_kit::test]
fn enter_applies_both_fields_and_shows_the_new_window(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    type_into("grid-where", "id > 6", cx);
    type_into("grid-order", "id desc", cx);
    enter(cx);
    let (clauses, reply) = applied(&mut commands);
    assert_eq!(clauses, ("id > 6".to_owned(), "id desc".to_owned()));
    // The rows stay while the server reads, and a second Enter is not sent.
    assert_eq!(rows(&panel, cx), ["1", "2", "3"]);
    assert_eq!(label("grid-status", cx).as_deref(), Some("filtering…"));
    enter(cx);
    assert!(commands.next().is_none());
    reply.send(Ok(page(&["9", "8"], false))).expect("waits");

    assert_eq!(rows(&panel, cx), ["9", "8"]);
    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–2 of 2"));
    assert_eq!(label("grid-status", cx).as_deref(), Some(""));
    assert_eq!(typed(&panel, cx), ("id > 6".into(), "id desc".into()));
}

#[gpui_kit::test]
fn empty_fields_show_the_table_unfiltered(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    click("grid-where", cx);
    enter(cx);

    let (clauses, _reply) = applied(&mut commands);
    assert_eq!(clauses, (String::new(), String::new()));
}

#[gpui_kit::test]
fn a_rejected_filter_keeps_the_rows_and_the_text_and_shows_why(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    type_into("grid-where", "nope = 1", cx);
    enter(cx);
    let (_, reply) = applied(&mut commands);
    let error = CoreError::UnexpectedResult("column \"nope\" does not exist".into());
    reply.send(Err(error)).expect("waits");

    let status = label("grid-status", cx).expect("a status line");
    assert!(
        status.contains("column \"nope\" does not exist"),
        "{status}"
    );
    assert_eq!(rows(&panel, cx), ["1", "2", "3"]);
    assert_eq!(typed(&panel, cx), ("nope = 1".into(), String::new()));
}

#[gpui_kit::test]
fn a_count_replaces_the_open_total_until_the_filter_changes(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–3 of 3+"));

    click("count-rows", cx);
    count(&mut commands, 1234);

    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–3 of 1234"));
    assert!(!shown("count-rows", cx));

    click("grid-where", cx);
    enter(cx);
    let (_, reply) = applied(&mut commands);
    reply.send(Ok(page(&["1"], true))).expect("waits");

    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–1 of 1+"));
    assert!(shown("count-rows", cx));
}

#[gpui_kit::test]
fn stopping_a_count_leaves_the_counter_as_it_was(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click("count-rows", cx);
    let BrowseCommand::CountRows(reply) = sent(&mut commands) else {
        panic!("expected a count");
    };

    click("stop-count", cx);
    assert!(matches!(sent(&mut commands), BrowseCommand::StopCount));
    let cancelled = CoreError::UnexpectedResult("canceling statement".into());
    reply.send(Err(cancelled)).expect("waits");

    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–3 of 3+"));
    assert!(shown("count-rows", cx));
    assert!(!shown("stop-count", cx));
}

#[gpui_kit::test]
fn another_table_starts_with_empty_fields_and_no_count(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    type_into("grid-where", "id = 1", cx);
    type_into("grid-order", "id", cx);
    click("count-rows", cx);
    count(&mut commands, 7);

    open_table("u", &panel, &mut commands, cx);

    assert_eq!(typed(&panel, cx), (String::new(), String::new()));
    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–3 of 3+"));
}

#[gpui_kit::test]
fn a_count_answered_after_its_filter_changed_is_dropped(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click("count-rows", cx);
    let BrowseCommand::CountRows(count) = sent(&mut commands) else {
        panic!("expected a count");
    };

    click("grid-where", cx);
    enter(cx);
    count.send(Ok(7)).expect("waits");
    let (_, reply) = applied(&mut commands);
    reply.send(Ok(page(&["1"], true))).expect("waits");

    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–1 of 1+"));
}

#[gpui_kit::test]
fn a_consoles_result_has_no_fields_and_no_count(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    assert!(shown("grid-where", cx));

    let result = RowSet {
        columns: window(&[], false).columns,
        rows: vec![vec![Some("1".into())]],
        has_more: true,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));

    assert!(!shown("grid-where", cx));
    assert!(!shown("grid-order", cx));
    assert!(!shown("count-rows", cx));
}

#[gpui_kit::test]
fn a_failed_page_read_is_not_asked_again_at_once(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    assert!(commands.next().is_none());
    let Some(BrowseCommand::GotoRow(_, reply)) = commands.pages.pop() else {
        panic!("expected a page read");
    };

    let lost = CoreError::UnexpectedResult("connection lost".into());
    reply.send(Err(lost)).expect("waits");

    assert_eq!(rows(&panel, cx), ["1", "2", "3"]);
    assert!(commands.next().is_none());
    assert!(commands.pages.is_empty());
}
