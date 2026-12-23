use std::time::Duration;

use df_core::keymap::Action;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Focusable, Modifiers, TestAppContext, VisualTestContext, point, px};

use super::{chord, drawn_rows, keys, open, select_orders, type_in};
use crate::explorer::tests::{click, dialog_open};

#[gpui_kit::test]
fn escape_and_a_click_outside_close_it_without_sending(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let editors = workspace.read_with(cx, |workspace, _| workspace.editors().clone());
    let editor_focused = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let console = editors
                .read(cx)
                .active_console()
                .expect("a console")
                .read(cx);
            console.editor().focus_handle(cx).is_focused(window)
        })
    };
    cx.update(|window, cx| {
        let console = editors.read(cx).active_console().expect("a console");
        let editor = console.read(cx).editor().clone();
        editor.focus_handle(cx).focus(window, cx);
    });

    keys(&chord(Action::FindAction), cx);
    // One press, although there is a query to clear.
    type_in("drop", cx);
    keys("escape", cx);
    assert!(!dialog_open(cx));
    assert!(editor_focused(cx));

    keys(&chord(Action::FindObject), cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_click(point(px(5.), px(300.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    // A click outside closes with a transition, which gives the focus back at its end.
    cx.executor().advance_clock(Duration::from_secs(1));
    assert!(editor_focused(cx));

    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn the_shortcuts_arrive_after_the_focused_dock_is_hidden(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    // The explorer has the focus, and then leaves the window.
    select_orders(&mut commands, cx);
    click("toggle-explorer".into(), cx);

    keys(&chord(Action::FindAction), cx);

    assert!(dialog_open(cx));
}

#[gpui_kit::test]
fn the_shortcuts_arrive_after_the_last_console_is_closed(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", 1u64), cx);
    });

    keys(&chord(Action::FindAction), cx);

    assert!(dialog_open(cx));
    // Nothing to execute it in.
    type_in("execute", cx);
    assert!(!drawn_rows(cx)[0].enabled);
}
