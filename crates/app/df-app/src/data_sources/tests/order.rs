//! The order of the list.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

use super::{click, form, listed, names_on_disk, open, panel, save};
use crate::workspace::tests::Folder;

fn disabled(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).disabled() == Some(true)
    })
}

fn middle_of(row: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("data-source", row)).bounds().center()
    })
}

#[gpui_kit::test]
fn a_moved_data_source_is_saved_in_its_place(cx: &mut TestAppContext) {
    let folder = Folder::new("order-move");
    save(&folder, &["a", "b", "c"]);
    let (workspace, cx) = open(&folder, cx);
    assert!(disabled("source-up", cx) && !disabled("source-down", cx));
    assert!(disabled("source-apply", cx));

    click("source-down", cx);
    assert_eq!(listed(cx), ["b", "a", "c"]);
    assert_eq!(form(&workspace, cx)[0], "a", "it stays selected");
    assert!(!disabled("source-up", cx) && !disabled("source-apply", cx));
    assert_eq!(names_on_disk(&folder), ["a", "b", "c"]);

    click("source-down", cx);
    assert!(disabled("source-down", cx));
    click("source-up", cx);
    click("source-apply", cx);
    assert_eq!(names_on_disk(&folder), ["b", "a", "c"]);
    assert!(disabled("source-apply", cx));
}

#[gpui_kit::test]
fn a_row_dropped_on_another_takes_its_place(cx: &mut TestAppContext) {
    let folder = Folder::new("order-drag");
    save(&folder, &["a", "b", "c"]);
    let (workspace, cx) = open(&folder, cx);
    let (from, to) = (middle_of(2, cx), middle_of(0, cx));

    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for position in [middle_of(1, cx), to] {
        cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());

    assert_eq!(listed(cx), ["c", "a", "b"]);
    click("source-revert", cx);
    assert_eq!(listed(cx), ["a", "b", "c"]);
    let unsaved = panel(&workspace, cx).read_with(cx, |panel, _| panel.has_unsaved_changes());
    assert!(!unsaved);
}
