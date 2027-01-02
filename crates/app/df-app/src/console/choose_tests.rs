//! What Execute runs and Explain explains: the selection, the statement of the caret's
//! line, or the one picked from the list a caret between statements opens.

use df_core::keymap::{Action, Keymap};
use gpui_kit::component::input::EditorState;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::ConsolePanel;
use super::error_mark_tests::write;
use super::reformat_tests::{press, select};
use super::tests::{Commands, console, open, sent};
use crate::backend::QueryCommand;
use crate::shortcuts::keystrokes;
use crate::workspace::tests::click;

/// A blank line between the second statement and the third.
const SCRIPT: &str = "select 1;\nselect 2;\n\nselect 3;\n";
const BLANK: usize = 20;

/// A console holding [`SCRIPT`], with its caret at `offset`.
fn at(offset: usize, cx: &mut TestAppContext) -> (Console, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open(cx);
    let panel = console(&workspace, cx);
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    write(SCRIPT, &editor, cx);
    select(offset..offset, &editor, cx);
    cx.run_until_parked();
    (Console { panel, editor }, commands, cx)
}

struct Console {
    panel: Entity<ConsolePanel>,
    editor: Entity<EditorState>,
}

impl Console {
    /// The statements listed and the highlighted one.
    fn listed(&self, cx: &mut VisualTestContext) -> Option<(Vec<String>, usize)> {
        self.panel.read_with(cx, |panel, _| {
            let (listed, highlighted) = panel.choices()?;
            let listed = listed.into_iter().map(str::to_owned).collect();
            Some((listed, highlighted))
        })
    }
}

fn execute(cx: &mut VisualTestContext) {
    let chord = Keymap::base()
        .shortcut(Action::Execute)
        .expect("Execute has a chord");
    press(&keystrokes(chord), cx);
}

fn run(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<String> {
    match sent(commands, cx)? {
        QueryCommand::Run { sql, .. } => Some(sql),
        _ => panic!("expected a run"),
    }
}

fn explained(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<String> {
    match sent(commands, cx)? {
        QueryCommand::Explain { sql, .. } => Some(sql),
        _ => panic!("expected an explain"),
    }
}

#[gpui_kit::test]
fn a_selection_runs_as_it_is(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(0, cx);
    select(7..BLANK, &console.editor, cx);

    execute(cx);

    assert_eq!(console.listed(cx), None);
    assert_eq!(run(&mut commands, cx).as_deref(), Some(&SCRIPT[7..BLANK]));
}

#[gpui_kit::test]
fn a_caret_inside_a_statement_runs_it(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(13, cx);

    execute(cx);

    assert_eq!(console.listed(cx), None);
    assert_eq!(run(&mut commands, cx).as_deref(), Some("select 2"));
}

#[gpui_kit::test]
fn a_caret_between_statements_asks_which_one_to_run(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(BLANK, cx);

    execute(cx);
    let nearest = ["select 2", "select 3", "select 1"].map(str::to_owned);
    assert_eq!(console.listed(cx), Some((nearest.to_vec(), 0)));
    assert_eq!(run(&mut commands, cx), None);

    press("down", cx);
    press("down", cx);
    press("down", cx);
    press("up", cx);
    assert_eq!(console.listed(cx), Some((nearest.to_vec(), 1)));

    press("enter", cx);
    assert_eq!(console.listed(cx), None);
    assert_eq!(run(&mut commands, cx).as_deref(), Some("select 3"));
}

#[gpui_kit::test]
fn execute_again_runs_the_highlighted_statement(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(BLANK, cx);

    click("run", cx);
    cx.run_until_parked();
    assert!(console.listed(cx).is_some());
    execute(cx);

    assert_eq!(console.listed(cx), None);
    assert_eq!(run(&mut commands, cx).as_deref(), Some("select 2"));
}

#[gpui_kit::test]
fn escape_typing_or_moving_the_caret_closes_the_list(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(BLANK, cx);

    execute(cx);
    press("escape", cx);
    assert_eq!(console.listed(cx), None);

    execute(cx);
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(console.listed(cx), None);

    write(SCRIPT, &console.editor, cx);
    select(BLANK..BLANK, &console.editor, cx);
    execute(cx);
    assert!(console.listed(cx).is_some());
    press("left", cx);
    assert_eq!(console.listed(cx), None);
    assert_eq!(run(&mut commands, cx), None);
}

#[gpui_kit::test]
fn explain_takes_a_selection_as_it_is(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(0, cx);
    select(7..BLANK, &console.editor, cx);

    click("explain", cx);

    assert_eq!(console.listed(cx), None);
    assert_eq!(
        explained(&mut commands, cx).as_deref(),
        Some(&SCRIPT[7..BLANK])
    );
}

#[gpui_kit::test]
fn explain_takes_the_statement_of_the_carets_line(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(13, cx);

    click("explain", cx);

    assert_eq!(console.listed(cx), None);
    assert_eq!(explained(&mut commands, cx).as_deref(), Some("select 2"));
}

#[gpui_kit::test]
fn explain_between_statements_asks_which_one_to_explain(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(BLANK, cx);

    click("explain", cx);
    cx.run_until_parked();
    let nearest = ["select 2", "select 3", "select 1"].map(str::to_owned);
    assert_eq!(console.listed(cx), Some((nearest.to_vec(), 0)));
    assert_eq!(explained(&mut commands, cx), None);

    press("down", cx);
    press("enter", cx);
    assert_eq!(console.listed(cx), None);
    assert_eq!(explained(&mut commands, cx).as_deref(), Some("select 3"));
}

#[gpui_kit::test]
fn explain_over_the_list_execute_opened_does_not_run(cx: &mut TestAppContext) {
    let (console, mut commands, cx) = at(BLANK, cx);

    execute(cx);
    click("explain", cx);
    cx.run_until_parked();
    assert!(console.listed(cx).is_some());
    press("enter", cx);

    assert_eq!(explained(&mut commands, cx).as_deref(), Some("select 2"));
}
