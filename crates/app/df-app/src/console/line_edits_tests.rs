//! The line edits from the keyboard, in the console's editor.

use std::ops::Range;

use gpui_kit::component::input::EditorState;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};

use super::reformat_tests::{console_with, press, select, selection, text};

/// Text and selection, the keystroke, and both afterwards.
type Case = (&'static str, Range<usize>, &'static str, Range<usize>);

/// Runs each case from the keyboard and takes it back with one undo.
fn check(keys: &str, cases: &[Case], cx: &mut TestAppContext) {
    let (editor, cx) = console_with("", cx);
    for (written, selected, edited, left) in cases.iter().cloned() {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.set_value(written, window, cx));
        });
        select(selected.clone(), &editor, cx);

        press(keys, cx);
        assert_eq!(text(&editor, cx), edited, "{written:?} {selected:?}");
        assert_eq!(selection(&editor, cx), left, "{written:?} {selected:?}");

        press("secondary-z", cx);
        assert_eq!(text(&editor, cx), written);
        assert_eq!(selection(&editor, cx), selected);
    }
}

#[gpui_kit::test]
fn the_chord_toggles_line_comments(cx: &mut TestAppContext) {
    check(
        "secondary-/",
        &[
            // A caret moves down a line.
            ("ab\ncd", 1..1, "-- ab\ncd", 7..7),
            ("-- ab\ncd", 4..4, "ab\ncd", 5..5),
            // Characters of two bytes before and inside the change.
            ("ñ\nñu", 3..6, "ñ\n-- ñu", 6..9),
            ("ab\ncd\nef", 1..4, "-- ab\n-- cd\nef", 4..10),
        ],
        cx,
    );
}

#[gpui_kit::test]
fn the_chord_duplicates_the_line_or_the_selection(cx: &mut TestAppContext) {
    check(
        "secondary-d",
        &[
            ("ab\ncd", 1..1, "ab\nab\ncd", 4..4),
            ("ab cd", 0..2, "abab cd", 2..4),
            ("", 0..0, "\n", 1..1),
            // A bracket is copied as it is, without a closing one.
            ("(", 0..1, "((", 1..2),
        ],
        cx,
    );
}

#[gpui_kit::test]
fn the_chord_joins_lines(cx: &mut TestAppContext) {
    check(
        "secondary-shift-j",
        &[
            ("ab\n  cd\nef", 1..1, "ab cd\nef", 2..2),
            ("ab\ncd\nef\ngh", 0..7, "ab cd ef\ngh", 2..2),
        ],
        cx,
    );
}

#[gpui_kit::test]
fn the_chord_toggles_the_case_of_the_selection(cx: &mut TestAppContext) {
    check(
        "secondary-shift-u",
        &[
            ("select a", 0..6, "SELECT a", 0..6),
            ("SELECT a", 0..6, "select a", 0..6),
        ],
        cx,
    );
}

#[gpui_kit::test]
fn a_caret_has_no_case_to_toggle(cx: &mut TestAppContext) {
    let (editor, cx) = console_with("select", cx);
    select(2..2, &editor, cx);

    press("secondary-shift-u", cx);

    assert_eq!(text(&editor, cx), "select");
    assert_eq!(selection(&editor, cx), 2..2);
}

#[gpui_kit::test]
fn a_reversed_selection_stays_reversed(cx: &mut TestAppContext) {
    let (editor, cx) = console_with("select a", cx);
    editor.update(cx, |editor, cx| {
        editor.set_selected_range_with_direction(0..6, true, cx);
    });

    press("secondary-shift-u", cx);

    assert_eq!(selections(&editor, cx), [(0..6, true)]);
}

#[gpui_kit::test]
fn every_cursor_is_edited_and_the_active_one_stays_first(cx: &mut TestAppContext) {
    const WRITTEN: &str = "ab\ncd\nef";
    let (editor, cx) = console_with(WRITTEN, cx);
    // The active selection is the later one in the text.
    editor.update(cx, |editor, cx| {
        editor.set_selections(vec![(6..8, false), (0..2, false)], cx);
    });

    press("secondary-shift-u", cx);

    assert_eq!(text(&editor, cx), "AB\ncd\nEF");
    assert_eq!(selections(&editor, cx), [(6..8, false), (0..2, false)]);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), WRITTEN);
}

#[gpui_kit::test]
fn an_edit_is_an_undo_step_apart_from_the_typing_around_it(cx: &mut TestAppContext) {
    let (editor, cx) = console_with("", cx);

    cx.simulate_input("a");
    press("secondary-d", cx);
    cx.simulate_input("b");
    assert_eq!(text(&editor, cx), "a\nab");

    for before in ["a\na", "a", ""] {
        press("secondary-z", cx);
        assert_eq!(text(&editor, cx), before);
    }
}

#[gpui_kit::test]
fn an_edit_opens_no_completion_menu(cx: &mut TestAppContext) {
    let (editor, cx) = console_with("sel", cx);
    select(0..3, &editor, cx);

    press("secondary-shift-u", cx);
    // An open menu would take the key and write its first keyword.
    press("enter", cx);

    assert_eq!(text(&editor, cx), "\n");
}

#[gpui_kit::test]
fn an_edit_does_not_scroll_back_to_the_start(cx: &mut TestAppContext) {
    let written = "select 1;\n".repeat(500);
    let (editor, cx) = console_with(&written, cx);
    select(3000..3000, &editor, cx);
    cx.run_until_parked();
    let scroll =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.scroll_offset());
    // The caret was revealed at an edge; leave it well inside the view instead.
    let edge = scroll(cx);
    assert!(f32::from(edge.y) < 0., "{edge:?}");
    editor.update(cx, |editor, cx| {
        editor.set_scroll_offset(point(edge.x, edge.y - px(200.)), cx);
    });
    cx.run_until_parked();
    let before = scroll(cx);
    assert_ne!(before, edge);

    press("secondary-/", cx);

    assert_eq!(scroll(cx), before);
}

fn selections(
    editor: &Entity<EditorState>,
    cx: &mut VisualTestContext,
) -> Vec<(Range<usize>, bool)> {
    editor.read_with(cx, |editor, _| editor.selections())
}
