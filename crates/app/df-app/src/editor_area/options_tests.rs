//! The editor settings on an open console, shown in two panes.

use std::ops::Range;

use df_core::Settings;
use gpui_kit::component::input::EditorState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::PaneCommand::SplitRight;
use super::panes_tests::{go_to, run, type_text, views};
use crate::preferences;
use crate::workspace::Workspace;
use crate::workspace::tests::{open, write};

type Views = [Entity<EditorState>; 2];

/// A console in two panes that holds `text`.
fn split<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Views, &'a mut VisualTestContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, text, cx);
    run(SplitRight, &workspace, cx);
    let views = views(&workspace, cx);
    (workspace, views, cx)
}

fn change(cx: &mut VisualTestContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|window, cx| {
        let mut settings = preferences::get(cx).clone();
        change(&mut settings);
        preferences::set(settings, cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn value(view: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    view.read_with(cx, |view, _| view.value().to_string())
}

/// Puts `text` alone in the console, with the caret of `view` after it.
fn start_over(view: &Entity<EditorState>, text: &str, cx: &mut VisualTestContext) {
    go_to(view, 0, 0, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.replace_all(text.to_owned(), window, cx));
    });
    cx.run_until_parked();
    go_to(view, 0, text.len() as u32, cx);
}

/// Whether the end of the first line is drawn below its start.
fn wraps(view: &Entity<EditorState>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| {
        let end = view.value().len();
        let top = |at: usize| view.range_to_bounds(&(at..at)).expect("on screen").top();
        top(end) > top(0)
    })
}

#[gpui_kit::test]
fn soft_wrap_and_line_numbers_change_both_views_at_once(cx: &mut TestAppContext) {
    let long = "select 1 as a, ".repeat(20);
    let (_, views, cx) = split(&long, cx);
    change(cx, |_| {});
    let gutter = |view: &Entity<EditorState>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.line_number_width())
    };
    let numbered: Vec<_> = views.iter().map(|view| gutter(view, cx)).collect();
    assert!(views.iter().all(|view| wraps(view, cx)));

    change(cx, |settings| {
        settings.soft_wrap = false;
        settings.line_numbers = false;
    });
    for (view, numbered) in views.iter().zip(&numbered) {
        assert!(!wraps(view, cx));
        assert!(gutter(view, cx) < *numbered);
    }

    change(cx, |settings| {
        settings.soft_wrap = true;
        settings.line_numbers = true;
    });
    for (view, numbered) in views.iter().zip(&numbered) {
        assert!(wraps(view, cx));
        assert_eq!(gutter(view, cx), *numbered);
    }
}

#[gpui_kit::test]
fn the_tab_key_indents_as_the_settings_say(cx: &mut TestAppContext) {
    let (_, views, cx) = split("", cx);
    for (tabs, size, indent) in [(false, 4, "    "), (false, 2, "  "), (true, 2, "\t")] {
        change(cx, |settings| {
            settings.indent_with_tabs = tabs;
            settings.indent_size = size;
        });
        for view in &views {
            start_over(view, "", cx);
            cx.simulate_keystrokes("tab");
            assert_eq!(value(view, cx), indent);
        }
    }
}

#[gpui_kit::test]
fn brackets_and_quotes_close_only_while_asked_to(cx: &mut TestAppContext) {
    let (_, views, cx) = split("", cx);
    for (close, typed) in [(true, "()''"), (false, "('")] {
        change(cx, |settings| settings.close_pairs = close);
        for view in &views {
            start_over(view, "", cx);
            type_text("(", cx);
            if close {
                cx.simulate_keystrokes("right");
            }
            type_text("'", cx);
            assert_eq!(value(view, cx), typed);
        }
    }
}

/// Whether the completion menu of `view` is open.
fn offers(view: &Entity<EditorState>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    view.read_with(cx, |view, _| view.completion_menu_state().open)
}

#[gpui_kit::test]
fn without_completion_while_typing_only_the_shortcut_opens_it(cx: &mut TestAppContext) {
    let (_, views, cx) = split("", cx);
    for view in &views {
        start_over(view, "", cx);
        type_text("sel", cx);
        assert!(offers(view, cx));
    }

    change(cx, |settings| settings.complete_while_typing = false);
    for view in &views {
        start_over(view, "", cx);
        type_text("sel", cx);
        assert!(!offers(view, cx));

        cx.simulate_keystrokes("secondary-space");
        assert!(offers(view, cx));
        // Typing narrows what was asked for, and ends it with the word.
        type_text("e", cx);
        assert!(offers(view, cx));
        type_text(" fro", cx);
        assert!(!offers(view, cx));
    }
}

#[gpui_kit::test]
fn the_statement_of_the_caret_is_framed_only_while_asked_to(cx: &mut TestAppContext) {
    const TEXT: &str = "select 1;\n\nselect 2;";
    let (workspace, views, cx) = split(TEXT, cx);
    let frames = |cx: &mut VisualTestContext| -> Vec<Vec<Range<usize>>> {
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            let console = workspace.editors().read(cx).active_console();
            let console = console.expect("a console is active").read(cx);
            console.current_statement_frames(cx)
        })
    };
    let none: Vec<Vec<Range<usize>>> = vec![Vec::new(), Vec::new()];
    assert_eq!(frames(cx), none);

    go_to(&views[0], 0, 3, cx);
    go_to(&views[1], 2, 3, cx);
    change(cx, |settings| settings.highlight_statement = true);
    let (first, second) = (0.."select 1".len(), 11..TEXT.len() - 1);
    assert_eq!(frames(cx), [vec![first.clone()], vec![second]]);

    // Between statements there is none to run without asking.
    go_to(&views[1], 1, 0, cx);
    assert_eq!(frames(cx), [vec![first], Vec::new()]);

    change(cx, |settings| settings.highlight_statement = false);
    assert_eq!(frames(cx), none);
}

#[gpui_kit::test]
fn a_new_console_starts_with_the_defaults(cx: &mut TestAppContext) {
    let (_, views, cx) = split(&"select 1 as a, ".repeat(20), cx);
    change(cx, |_| {});
    for view in &views {
        assert!(wraps(view, cx));
        assert!(view.read_with(cx, |view, _| view.line_number_width()) > gpui_kit::px(30.));
    }
    for view in &views {
        start_over(view, "", cx);
        cx.simulate_keystrokes("tab");
        type_text("(", cx);
        assert_eq!(value(view, cx), "    ()");
    }
}
