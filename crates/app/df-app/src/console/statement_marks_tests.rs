//! The result and time of each statement that ran, against the fake backend.

use std::time::{Duration, UNIX_EPOCH};

use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::ExecOutcome;
use gpui_kit::component::input::EditorState;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::ConsolePanel;
use super::error_mark_tests::{Reply, start, write};
use super::reformat_tests::select;
use super::unknown_tables_tests::open_console;
use crate::backend::RunReport;

/// The time shown at the end of each marked line, by the byte where it ends.
fn times(console: &Entity<ConsolePanel>, cx: &mut VisualTestContext) -> Vec<(usize, String)> {
    cx.run_until_parked();
    console.read_with(cx, |console, cx| {
        console
            .statement_marks
            .times(console.editor.read(cx).text())
    })
}

/// Answers that the statements of `sql` ran, taking 1 ms, 2 ms and so on, and that
/// the one at `failing` failed and ended the run.
fn answer(sql: &str, reply: Reply, failing: Option<usize>, cx: &mut VisualTestContext) {
    let split = df_sql::split(sql);
    let ran = failing.map_or(split.len(), |index| index + 1);
    let statements = split.iter().take(ran).enumerate();
    let statements = statements.map(|(index, statement)| StatementResult {
        sql: statement.text.to_owned(),
        span: statement.span.clone(),
        line: 1,
        outcome: match Some(index) == failing {
            true => Err(CoreError::UnexpectedResult("boom".into())),
            false => Ok(ExecOutcome::Command { rows_affected: 0 }),
        },
        started_at: UNIX_EPOCH,
        elapsed: Duration::from_millis(index as u64 + 1),
        notices: Vec::new(),
    });
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: statements.collect(),
            not_run: split.len() - ran,
            transaction: None,
        },
        tx_state: TxState::Idle,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

/// The failure of each mark, in order.
fn failed(console: &Entity<ConsolePanel>, cx: &mut VisualTestContext) -> Vec<bool> {
    console.read_with(cx, |console, _| console.statement_marks.failed())
}

fn type_at(at: usize, typed: &str, editor: &Entity<EditorState>, cx: &mut VisualTestContext) {
    select(at..at, editor, cx);
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert(typed, window, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_statement_that_ran_has_its_result_and_time(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = open_console(cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    let text = "select 1; -- one\nselect 2;";
    write(text, &editor, cx);
    select(0..0, &editor, cx);

    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, None, cx);

    let line_end = text.find('\n').expect("two lines");
    assert_eq!(times(&console, cx), [(line_end, "1 ms".into())]);
    assert_eq!(failed(&console, cx), [false]);
}

#[gpui_kit::test]
fn a_script_marks_each_statement_that_ran(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = open_console(cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    let text = "select 1; select 2;\nselect x;\nselect 4;";
    write(text, &editor, cx);

    let (sql, reply) = start("run-script", &mut commands, cx);
    answer(&sql, reply, Some(2), cx);

    let first = text.find('\n').expect("three lines");
    let second = first + 1 + "select x;".len();
    assert_eq!(
        times(&console, cx),
        [(first, "1 ms · 2 ms".into()), (second, "3 ms".into())]
    );
    assert_eq!(failed(&console, cx), [false, false, true]);
}

#[gpui_kit::test]
fn an_edit_clears_the_mark_of_its_statement_only(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = open_console(cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    write("select 1;\nselect 2", &editor, cx);
    let (sql, reply) = start("run-script", &mut commands, cx);
    answer(&sql, reply, None, cx);

    // A line above moves both marks, and a new line below changes neither.
    type_at(0, "select 0;\n", &editor, cx);
    type_at("select 0;\nselect 1;\nselect 2".len(), "\n", &editor, cx);
    assert_eq!(
        times(&console, cx),
        [(19, "1 ms".into()), (28, "2 ms".into())]
    );

    // Typed against the end of the second, which has no semicolon.
    type_at(28, "0", &editor, cx);
    assert_eq!(times(&console, cx), [(19, "1 ms".into())]);

    type_at("select 0;\nsel".len(), "x", &editor, cx);
    assert!(times(&console, cx).is_empty());
}

#[gpui_kit::test]
fn the_next_run_clears_the_marks(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = open_console(cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    write("select 1", &editor, cx);
    let (sql, reply) = start("run", &mut commands, cx);
    answer(&sql, reply, None, cx);
    assert!(!times(&console, cx).is_empty());

    let _unanswered = start("run", &mut commands, cx);
    assert!(times(&console, cx).is_empty());
}
