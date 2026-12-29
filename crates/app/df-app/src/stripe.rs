//! The strips on the window's edges: a button for each dock, on the side where the dock
//! opens.

use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use crate::icons::icon_button;
use crate::toolbar::toggle;

const WIDTH: Pixels = px(34.);

pub fn stripe(area: &Entity<DockArea>, cx: &App) -> impl IntoElement {
    let button = |id, icon, name, dock| toggle(icon_button(id, icon, name), dock, area, cx);
    strip(cx)
        .border_r_1()
        .child(button(
            "stripe-explorer",
            IconName::FolderTree,
            "Explorer",
            DockPlacement::Left,
        ))
        .child(button(
            "stripe-output",
            IconName::SquareTerminal,
            "Output",
            DockPlacement::Bottom,
        ))
}

/// The right edge's, unless nothing opens there.
pub fn right_stripe(area: &Entity<DockArea>, cx: &App) -> Option<impl IntoElement> {
    let right = DockPlacement::Right;
    area.read(cx).has_dock(right).then(|| {
        let button = icon_button("stripe-files", IconName::Files, "Files");
        strip(cx)
            .border_l_1()
            .child(toggle(button, right, area, cx))
    })
}

fn strip(cx: &App) -> Div {
    v_flex()
        .w(WIDTH)
        .h_full()
        .flex_none()
        .items_center()
        .justify_between()
        .py_1()
        .bg(cx.theme().title_bar)
        .border_color(cx.theme().border)
}
