//! The strips on the window's edges: a button for each dock, on the side where the dock
//! opens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::dock::DockArea;
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use crate::icons::action_button;
use crate::tool_window::ToolWindow;
use crate::toolbar::toggle;

const WIDTH: Pixels = px(34.);

pub fn stripe(area: &Entity<DockArea>, cx: &App) -> impl IntoElement {
    strip(cx)
        .border_r_1()
        .child(button(
            "stripe-explorer",
            IconName::FolderTree,
            "Explorer",
            ToolWindow::Explorer,
            area,
            cx,
        ))
        .child(button(
            "stripe-output",
            IconName::SquareTerminal,
            "Output",
            ToolWindow::Output,
            area,
            cx,
        ))
}

/// The right edge's, unless nothing opens there.
pub fn right_stripe(area: &Entity<DockArea>, cx: &App) -> Option<impl IntoElement> {
    let files = ToolWindow::Files;
    area.read(cx).has_dock(files.dock()).then(|| {
        strip(cx).border_l_1().child(button(
            "stripe-files",
            IconName::Files,
            "Files",
            files,
            area,
            cx,
        ))
    })
}

fn button(
    id: &'static str,
    icon: IconName,
    name: &'static str,
    tool: ToolWindow,
    area: &Entity<DockArea>,
    cx: &App,
) -> Button {
    let button = action_button(id, icon, name, tool.action(), cx);
    toggle(button, tool.dock(), area, cx)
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
