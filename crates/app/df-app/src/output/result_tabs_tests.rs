use df_core::Settings;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, Entity, TestAppContext, VisualTestContext};

use super::tests::{Commands, answer, on_screen, open, rows, run_request, statement, titles};
use super::{ConsoleOutput, View};
use crate::backend::Backend;
use crate::preferences;
use crate::workspace::tests::{click, open_set};

const A: &str = "select * from s.a";
const B: &str = "select * from s.b";

/// Runs from the toolbar and answers with one statement of each of `sqls`.
fn run(commands: &mut Commands, sqls: &[&str], cx: &mut VisualTestContext) {
    click("run", cx);
    cx.run_until_parked();
    let (_, _, reply) = run_request(commands);
    answer(reply, sqls.iter().map(|sql| rows(sql)).collect(), 0);
    cx.run_until_parked();
}

/// Clicks a control of the output's tab strip.
fn press(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn view(output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext) -> View {
    output.read_with(cx, |output, _| output.view())
}

#[gpui_kit::test]
fn a_run_replaces_the_result_tabs_unless_the_console_asks_for_new_ones(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run(&mut commands, &[A, A], cx);
    run(&mut commands, &[A, B], cx);
    let output = on_screen(&workspace, cx);
    assert_eq!(titles(&output, cx), ["s.a", "s.b"]);

    press("results-in-new-tabs", cx);
    run(&mut commands, &[A, B], cx);
    assert_eq!(titles(&output, cx), ["s.a", "s.b", "s.a 2", "s.b 2"]);
    assert_eq!(view(&output, cx), View::Result(3));

    press("results-in-new-tabs", cx);
    run(&mut commands, &[B], cx);
    assert_eq!(titles(&output, cx), ["s.b"]);
    assert_eq!(view(&output, cx), View::Result(0));
}

#[gpui_kit::test]
fn the_choice_belongs_to_one_console(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("results-in-new-tabs", cx);
    let first = on_screen(&workspace, cx);
    click("new-console", cx);
    let second = on_screen(&workspace, cx);

    let chosen = |output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext| {
        output.read_with(cx, |output, _| output.results_in_new_tabs())
    };
    assert!(chosen(&first, cx));
    assert!(!chosen(&second, cx));
}

#[gpui_kit::test]
fn a_new_console_starts_as_the_setting_says_and_switches_alone(cx: &mut TestAppContext) {
    let settings = Settings {
        open_results_in_new_tab: true,
        ..Settings::default()
    };
    let set = |cx: &mut App| preferences::set(settings, cx);
    let (workspace, cx) = open_set(Backend::disconnected(), None, set, cx);
    let chosen = |output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext| {
        output.read_with(cx, |output, _| output.results_in_new_tabs())
    };
    let first = on_screen(&workspace, cx);
    assert!(chosen(&first, cx));

    press("results-in-new-tabs", cx);
    click("new-console", cx);
    let second = on_screen(&workspace, cx);

    assert!(!chosen(&first, cx));
    assert!(chosen(&second, cx));
}

#[gpui_kit::test]
fn closing_a_result_tab_keeps_a_sensible_selection(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run(&mut commands, &[A, B, "select 1", "select * from s.d"], cx);
    let output = on_screen(&workspace, cx);
    output.update(cx, |output, cx| output.select(View::Result(1), cx));

    // Another tab: the same result stays on screen.
    press(("close-result", 0_usize), cx);
    assert_eq!(titles(&output, cx), ["s.b", "Result", "s.d"]);
    assert_eq!(view(&output, cx), View::Result(0));

    // The one on screen: its right neighbour takes its place.
    press(("close-result", 0_usize), cx);
    assert_eq!(titles(&output, cx), ["Result", "s.d"]);
    assert_eq!(view(&output, cx), View::Result(0));

    // The one on screen, last in the row: its left neighbour.
    output.update(cx, |output, cx| output.select(View::Result(1), cx));
    press(("close-result", 1_usize), cx);
    assert_eq!(view(&output, cx), View::Result(0));

    press(("close-result", 0_usize), cx);
    assert!(titles(&output, cx).is_empty());
    assert_eq!(view(&output, cx), View::Messages);
}

#[gpui_kit::test]
fn closing_a_result_from_the_messages_stays_there(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run(&mut commands, &[A, B], cx);
    let output = on_screen(&workspace, cx);
    output.update(cx, |output, cx| output.select(View::Messages, cx));

    press(("close-result", 1_usize), cx);

    assert_eq!(titles(&output, cx), ["s.a"]);
    assert_eq!(view(&output, cx), View::Messages);
}

fn pins(output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext) -> Vec<bool> {
    output.read_with(cx, |output, _| {
        let results = output.results();
        (0..results.tabs().len())
            .map(|ix| results.is_pinned(ix))
            .collect()
    })
}

#[gpui_kit::test]
fn a_pinned_tab_stays_until_unpinned(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run(&mut commands, &[A], cx);
    let output = on_screen(&workspace, cx);
    let kept = output.read_with(cx, |output, _| output.results().tabs()[0].clone());

    press(("pin-result", 0_usize), cx);
    run(&mut commands, &[A], cx);
    assert_eq!(titles(&output, cx), ["s.a", "s.a 2"]);
    assert_eq!(pins(&output, cx), [true, false]);
    assert_eq!(view(&output, cx), View::Result(1));
    output.read_with(cx, |output, _| assert_eq!(output.results().tabs()[0], kept));

    press(("pin-result", 0_usize), cx);
    run(&mut commands, &[B], cx);
    assert_eq!(titles(&output, cx), ["s.b"]);
}

#[gpui_kit::test]
fn a_pinned_tab_can_be_closed(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run(&mut commands, &[A, B], cx);
    let output = on_screen(&workspace, cx);
    press(("pin-result", 0_usize), cx);
    // Pinning leaves the result on screen as it was.
    assert_eq!(view(&output, cx), View::Result(1));

    press(("close-result", 0_usize), cx);
    assert_eq!(titles(&output, cx), ["s.b"]);
    assert_eq!(pins(&output, cx), [false]);
}

#[gpui_kit::test]
fn a_run_without_rows_leaves_the_tabs(cx: &mut TestAppContext) {
    for new_tabs in [false, true] {
        let (workspace, mut commands, cx) = open(cx);
        if new_tabs {
            press("results-in-new-tabs", cx);
        }
        run(&mut commands, &[A], cx);
        click("run", cx);
        cx.run_until_parked();
        let (_, _, reply) = run_request(&mut commands);
        let command = Ok(df_driver_api::ExecOutcome::Command { rows_affected: 1 });
        answer(reply, vec![statement("update s.a set x = 1", command)], 0);

        let output = on_screen(&workspace, cx);
        assert_eq!(titles(&output, cx), ["s.a"]);
        assert_eq!(view(&output, cx), View::Messages);
    }
}
