//! The strip on the window's left edge: a button for each dock, on the side of it where
//! the dock opens.

use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use crate::icons::icon_button;
use crate::toolbar::toggle;

const WIDTH: Pixels = px(34.);

pub fn stripe(area: &Entity<DockArea>, cx: &App) -> impl IntoElement {
    let button = |id, icon, name, dock| toggle(icon_button(id, icon, name), dock, area, cx);
    v_flex()
        .w(WIDTH)
        .h_full()
        .flex_none()
        .items_center()
        .justify_between()
        .py_1()
        .bg(cx.theme().title_bar)
        .border_r_1()
        .border_color(cx.theme().border)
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
