//! Reformat code from the keyboard, in the console's editor.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::workspace::tests::open;

/// A console whose editor holds `text`, with nothing to undo yet.
pub(super) fn console_with<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<EditorState>, &'a mut VisualTestContext) {
    let (workspace, cx) = open(cx);
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
    });
    cx.run_until_parked();
    (editor, cx)
}

pub(super) fn select(
    range: Range<usize>,
    editor: &Entity<EditorState>,
    cx: &mut VisualTestContext,
) {
    editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
}

pub(super) fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

pub(super) fn text(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.value().to_string())
}

pub(super) fn selection(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> Range<usize> {
    editor.read_with(cx, |editor, _| editor.selected_range())
}

#[gpui_kit::test]
fn the_chord_reformats_the_whole_text_and_one_undo_restores_it(cx: &mut TestAppContext) {
    const WRITTEN: &str = "SELECT  a,b FROM t   WHERE a=1;\n\n\nSELECT 2;\n";
    let (editor, cx) = console_with(WRITTEN, cx);

    press("secondary-alt-l", cx);
    assert_eq!(
        text(&editor, cx),
        "select a, b\nfrom t\nwhere a = 1;\nselect 2;\n"
    );

    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), WRITTEN);
}

#[gpui_kit::test]
fn the_caret_stays_at_its_token(cx: &mut TestAppContext) {
    const WRITTEN: &str = "SELECT   a   FROM t";
    let (editor, cx) = console_with(WRITTEN, cx);
    // In front of `FROM`, inside it, behind `a` among the blanks, and at the end.
    for (written, formatted) in [(13, 9), (15, 11), (11, 8), (WRITTEN.len(), 15)] {
        select(written..written, &editor, cx);
        press("secondary-alt-l", cx);
        assert_eq!(text(&editor, cx), "select a\nfrom t");
        assert_eq!(selection(&editor, cx), formatted..formatted, "{written}");
        press("secondary-z", cx);
        assert_eq!(text(&editor, cx), WRITTEN);
    }
}

#[gpui_kit::test]
fn a_selection_is_all_that_changes_and_stays_selected(cx: &mut TestAppContext) {
    const WRITTEN: &str = "SELECT  1;\nSELECT  A  FROM  t;\nSELECT  3;";
    let (editor, cx) = console_with(WRITTEN, cx);
    // The second line with its line break, which has to outlive the reformat.
    select(11..31, &editor, cx);

    press("secondary-alt-l", cx);

    assert_eq!(
        text(&editor, cx),
        "SELECT  1;\nselect A\nfrom t;\nSELECT  3;"
    );
    assert_eq!(selection(&editor, cx), 11..28);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), WRITTEN);
}

#[gpui_kit::test]
fn formatted_text_is_left_untouched(cx: &mut TestAppContext) {
    let (editor, cx) = console_with("select 1\nfrom t;\n", cx);
    // Something to undo, which a second entry would hide.
    select(17..17, &editor, cx);
    cx.simulate_input("\n");
    let changes = Rc::new(Cell::new(0));
    let counted = changes.clone();
    let _events = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event, _| {
            if matches!(event, InputEvent::Change) {
                counted.set(counted.get() + 1);
            }
        })
    });

    press("secondary-alt-l", cx);
    select(0..8, &editor, cx);
    press("secondary-alt-l", cx);

    assert_eq!(changes.get(), 0);
    assert_eq!(selection(&editor, cx), 0..8);
    press("secondary-z", cx);
    assert_eq!(text(&editor, cx), "select 1\nfrom t;\n");
}

#[gpui_kit::test]
fn dollar_quoted_bodies_and_comments_survive(cx: &mut TestAppContext) {
    const BODY: &str = "$$\n  SELECT   'A'  ;  -- Keep\n$$";
    const COMMENT: &str = "-- SELECT   Me";
    let (editor, cx) = console_with(&format!("{COMMENT}\nDO   {BODY};"), cx);

    press("secondary-alt-l", cx);

    assert_eq!(text(&editor, cx), format!("{COMMENT}\ndo {BODY};"));
}
