//! Find and Replace from the keyboard and the bar's buttons.

use std::ops::Range;

use df_core::keymap::{Action, Keymap};
use gpui_kit::component::input::EditorState;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};

use super::reformat_tests::{console_with, press, select, selection, text};
use crate::explorer::tests::label;
use crate::shortcuts::keystrokes;
use crate::workspace::tests::click;

/// Four matches of `as`, in any case.
const SQL: &str = "select 1 as a, 2 AS b,\n3 as c, 4 As d";
const MATCHES: [Range<usize>; 4] = [9..11, 17..19, 25..27, 33..35];

fn open(action: Action, cx: &mut VisualTestContext) {
    let chord = Keymap::base()
        .shortcut(action)
        .expect("the action has a chord");
    press(&keystrokes(chord), cx);
}

fn type_in(typed: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(typed);
    cx.run_until_parked();
}

fn counter(cx: &mut VisualTestContext) -> Option<String> {
    label("find-count", cx)
}

fn focused(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| editor.focus_handle(cx).is_focused(window))
}

/// Opens Replace for `query`, with `replacement` typed in its field.
fn replacing(query: &str, replacement: &str, cx: &mut VisualTestContext) {
    open(Action::Replace, cx);
    type_in(query, cx);
    press("tab", cx);
    type_in(replacement, cx);
}

#[gpui_kit::test]
fn typing_a_query_counts_the_matches_and_enter_moves_to_the_next(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);

    open(Action::Find, cx);
    assert!(!focused(&editor, cx));
    assert_eq!(counter(cx), None);
    type_in("as", cx);
    assert_eq!(counter(cx).as_deref(), Some("1/4"));
    assert_eq!(selection(&editor, cx), MATCHES[0]);

    press("enter", cx);
    assert_eq!(counter(cx).as_deref(), Some("2/4"));
    assert_eq!(selection(&editor, cx), MATCHES[1]);
    assert_eq!(text(&editor, cx), SQL);
}

#[gpui_kit::test]
fn shift_enter_goes_back_and_wraps_around_the_text(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    open(Action::Find, cx);
    type_in("as", cx);

    press("shift-enter", cx);
    assert_eq!(counter(cx).as_deref(), Some("4/4"));
    assert_eq!(selection(&editor, cx), MATCHES[3]);
    press("enter", cx);
    assert_eq!(counter(cx).as_deref(), Some("1/4"));
}

#[gpui_kit::test]
fn the_buttons_step_through_the_matches(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    open(Action::Find, cx);
    type_in("as", cx);

    click("find-next", cx);
    assert_eq!(counter(cx).as_deref(), Some("2/4"));
    click("find-previous", cx);
    assert_eq!(counter(cx).as_deref(), Some("1/4"));
    click("find-close", cx);
    assert_eq!(counter(cx), None);
    assert!(focused(&editor, cx));
}

#[gpui_kit::test]
fn the_query_starts_as_the_selection_and_stays_on_it(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    select(MATCHES[2].clone(), &editor, cx);

    open(Action::Find, cx);

    assert_eq!(counter(cx).as_deref(), Some("3/4"));
    assert_eq!(selection(&editor, cx), MATCHES[2]);
}

#[gpui_kit::test]
fn a_query_without_matches_counts_none(cx: &mut TestAppContext) {
    let (_, cx) = console_with(SQL, cx);
    open(Action::Find, cx);

    type_in("zzz", cx);
    press("enter", cx);

    assert_eq!(counter(cx).as_deref(), Some("0/0"));
}

#[gpui_kit::test]
fn escape_closes_the_bar_and_returns_to_the_editor(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    open(Action::Find, cx);
    type_in("as", cx);

    press("escape", cx);
    assert_eq!(counter(cx), None);
    assert!(focused(&editor, cx));
    assert_eq!(selection(&editor, cx), MATCHES[0]);

    // From the editor too, with the bar open.
    open(Action::Find, cx);
    click_editor(&editor, cx);
    press("escape", cx);
    assert_eq!(counter(cx), None);
}

fn click_editor(editor: &Entity<EditorState>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| editor.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn escape_closes_the_bar_from_its_buttons(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    replacing("as", "like", cx);
    // Replace, the next control after its field.
    press("tab", cx);

    press("escape", cx);

    assert_eq!(counter(cx), None);
    assert!(focused(&editor, cx));
}

#[gpui_kit::test]
fn enter_in_the_replacement_field_replaces(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    replacing("as", "like", cx);

    press("enter", cx);

    assert_eq!(text(&editor, cx), SQL.replacen("as", "like", 1));
}

#[gpui_kit::test]
fn editing_the_text_updates_the_counter(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    open(Action::Find, cx);
    type_in("as", cx);

    click_editor(&editor, cx);
    select(0..0, &editor, cx);
    type_in("as ", cx);

    assert_eq!(counter(cx).as_deref(), Some("2/5"));
    // The edit moved no selection of the user's.
    assert_eq!(selection(&editor, cx), 3..3);
}

#[gpui_kit::test]
fn replace_changes_the_current_match_and_moves_to_the_next(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    replacing("as", "was", cx);

    click("replace-one", cx);
    cx.run_until_parked();

    let replaced = SQL.replacen("as", "was", 1);
    assert_eq!(text(&editor, cx), replaced);
    // Past the replacement, which holds the query.
    assert_eq!(selection(&editor, cx), 18..20);
    assert_eq!(counter(cx).as_deref(), Some("2/4"));

    press("enter", cx);
    assert_eq!(text(&editor, cx), replaced.replacen("AS", "was", 1));

    click_editor(&editor, cx);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), replaced);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), SQL);
}

#[gpui_kit::test]
fn replace_all_is_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = console_with(SQL, cx);
    replacing("as", "like", cx);

    click("replace-all", cx);
    cx.run_until_parked();

    assert_eq!(
        text(&editor, cx),
        "select 1 like a, 2 like b,\n3 like c, 4 like d"
    );
    assert_eq!(counter(cx).as_deref(), Some("0/0"));
    press("escape", cx);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), SQL);
}

#[gpui_kit::test]
fn find_turns_replace_back_into_find(cx: &mut TestAppContext) {
    let (_, cx) = console_with(SQL, cx);
    open(Action::Replace, cx);
    assert!(shows("replace-all", cx));

    open(Action::Find, cx);

    assert!(!shows("replace-all", cx));
}

fn shows(id: &'static str, cx: &mut VisualTestContext) -> bool {
    use gpui_kit::test::TestWindowExt;

    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}
