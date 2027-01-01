//! The mark where the server says a run failed, against the fake backend.

use std::ops::Range;
use std::time::{Duration, UNIX_EPOCH};

use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::{DriverError, ErrorKind, ExecOutcome};
use gpui_kit::component::input::EditorState;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::reformat_tests::select;
use super::tests::sent;
use super::unknown_tables_tests::{catalog_request, list_catalog, marks, open};
use crate::backend::{QueryCommand, RunReport};
use crate::explorer::tests::Commands;
use crate::workspace::tests::click;

pub(super) type Reply = oneshot::Sender<Result<RunReport, CoreError>>;

const MESSAGE: &str = "[42601] syntax error";

pub(super) fn write(text: &str, editor: &Entity<EditorState>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
    });
    cx.run_until_parked();
}

/// Presses `button` and gives what the run sent, still unanswered.
pub(super) fn start(
    button: &'static str,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (String, Reply) {
    click(button, cx);
    let Some(QueryCommand::Run { sql, reply, .. }) = sent(commands, cx) else {
        panic!("expected a run");
    };
    (sql, reply)
}

/// A failure at the 1-based character `position` of its statement, if it has one.
fn failure(position: Option<u32>) -> CoreError {
    let error = DriverError {
        code: Some("42601".into()),
        position,
        ..DriverError::new(ErrorKind::Server, "syntax error")
    };
    error.into()
}

/// Answers that the statements of `sql` before `failing` ran, and that one failed.
fn answer(
    sql: &str,
    reply: Reply,
    failing: usize,
    position: Option<u32>,
    cx: &mut VisualTestContext,
) {
    let split = df_sql::split(sql);
    let statements = split.iter().take(failing + 1).enumerate();
    let statements = statements.map(|(index, statement)| StatementResult {
        sql: statement.text.to_owned(),
        span: statement.span.clone(),
        line: 1,
        outcome: match index == failing {
            true => Err(failure(position)),
            false => Ok(ExecOutcome::Command { rows_affected: 0 }),
        },
        started_at: UNIX_EPOCH,
        elapsed: Duration::from_millis(1),
        notices: Vec::new(),
    });
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: statements.collect(),
            not_run: split.len() - failing - 1,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

/// Where `word` is in `text`, the first time.
fn at(text: &str, word: &str) -> Range<usize> {
    let start = text.find(word).expect("the word is there");
    start..start + word.len()
}

fn marked(range: Range<usize>) -> [(Range<usize>, String); 1] {
    // The popover reads Markdown.
    [(range, MESSAGE.replace('[', r"\[").replace(']', r"\]"))]
}

#[gpui_kit::test]
fn the_caret_statement_is_marked_where_it_failed(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let text = "select 1;\nselect * fron pg_class;";
    write(text, &editor, cx);
    select(text.len()..text.len(), &editor, cx);

    let (sql, reply) = start("run", &mut commands, cx);
    assert_eq!(sql, "select * fron pg_class");
    answer(&sql, reply, 0, Some(10), cx);

    assert_eq!(marks(&editor, cx), marked(at(text, "fron")));
}

#[gpui_kit::test]
fn a_selection_run_is_marked_inside_the_selection(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let text = "select fron; select 1 fron x; select 2";
    write(text, &editor, cx);
    let selected = at(text, "select 1 fron x");
    select(selected.clone(), &editor, cx);

    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, 0, Some(10), cx);

    let start = selected.start + "select 1 ".len();
    assert_eq!(marks(&editor, cx), marked(start..start + "fron".len()));
}

#[gpui_kit::test]
fn a_script_run_marks_the_statement_that_failed(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    // Characters wider than a byte, in an earlier statement and before the error.
    let text = "select 'año';\nselect 'ñ€𝄞' x_1$ frm t;";
    write(text, &editor, cx);

    let (sql, reply) = start("run-script", &mut commands, cx);
    let position = sql[at(&sql, "select 'ñ").start..]
        .chars()
        .position(|c| c == 'x')
        .expect("the alias is there");
    answer(&sql, reply, 1, Some(position as u32 + 1), cx);

    assert_eq!(marks(&editor, cx), marked(at(text, "x_1$")));
}

#[gpui_kit::test]
fn punctuation_and_the_end_of_the_statement_mark_one_character(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let text = "select (,1)";
    write(text, &editor, cx);

    for (position, expected) in [(9, at(text, ",")), (12, at(text, ")"))] {
        let (sql, reply) = start("run", &mut commands, cx);
        answer(&sql, reply, 0, Some(position), cx);
        assert_eq!(marks(&editor, cx), marked(expected), "{position}");
    }
}

#[gpui_kit::test]
fn an_edit_and_the_next_run_clear_the_mark(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    write("selec 1", &editor, cx);
    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, 0, Some(1), cx);
    assert!(!marks(&editor, cx).is_empty());

    write("selec 12", &editor, cx);
    assert!(marks(&editor, cx).is_empty());

    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, 0, Some(1), cx);
    assert!(!marks(&editor, cx).is_empty());

    let _unanswered = start("run", &mut commands, cx);
    assert!(marks(&editor, cx).is_empty());
}

#[gpui_kit::test]
fn a_late_answer_marks_neither_an_edited_text_nor_over_a_newer_run(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    write("selec 1", &editor, cx);
    let (sql, reply) = start("run", &mut commands, cx);
    write("selec 12", &editor, cx);
    answer(&sql, reply, 0, Some(1), cx);
    assert!(marks(&editor, cx).is_empty());

    let (sql, older) = start("run", &mut commands, cx);
    let _newer = start("run", &mut commands, cx);
    answer(&sql, older, 0, Some(1), cx);
    assert!(marks(&editor, cx).is_empty());
}

#[gpui_kit::test]
fn a_failure_without_a_position_marks_nothing(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    write("selec 1", &editor, cx);

    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, 0, None, cx);
    assert!(marks(&editor, cx).is_empty());

    let (_, reply) = start("run", &mut commands, cx);
    let refused = CoreError::UnexpectedResult("no connection".into());
    assert!(reply.send(Err(refused)).is_ok(), "the console still waits");
    cx.run_until_parked();
    assert!(marks(&editor, cx).is_empty());
}

#[gpui_kit::test]
fn the_unknown_table_and_the_error_are_marked_together(cx: &mut TestAppContext) {
    let (editor, mut commands, cx) = open(cx);
    let catalog = catalog_request(&mut commands);
    let text = "selec 1;\nselect * from catalog.nope;";
    write(text, &editor, cx);
    select(0..0, &editor, cx);
    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, 0, Some(1), cx);
    let error = marked(at(text, "selec"))[0].clone();

    // Reading the schema marks the unknown table after the error.
    list_catalog(catalog, cx);

    let found = marks(&editor, cx);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], error);
    assert_eq!(found[1].0, at(text, "nope"));

    // And the other way round, with both on the same word.
    select(text.len()..text.len(), &editor, cx);
    let (sql, reply) = start("run", &mut commands, cx);
    assert_eq!(marks(&editor, cx), found[1..]);
    let position = at(&sql, "nope").start as u32 + 1;
    answer(&sql, reply, 0, Some(position), cx);

    let ranges: Vec<_> = marks(&editor, cx).into_iter().map(|mark| mark.0).collect();
    assert_eq!(ranges, [at(text, "nope"), at(text, "nope")]);
}
