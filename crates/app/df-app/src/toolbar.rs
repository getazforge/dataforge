use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::component::{ActiveTheme, IconName, Selectable, Sizable, h_flex};
use gpui_kit::*;

/// The row above the docks, with a toggle for each one.
pub fn toolbar(area: &Entity<DockArea>, cx: &App) -> impl IntoElement {
    h_flex()
        .justify_center()
        .gap_1()
        .py_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(toggle(
            Button::new("toggle-explorer")
                .icon(IconName::PanelLeft)
                .tooltip("Explorer"),
            DockPlacement::Left,
            area,
            cx,
        ))
        .child(toggle(
            Button::new("toggle-output")
                .icon(IconName::PanelBottom)
                .tooltip("Output"),
            DockPlacement::Bottom,
            area,
            cx,
        ))
}

fn toggle(button: Button, placement: DockPlacement, area: &Entity<DockArea>, cx: &App) -> Button {
    let open = area.read(cx).is_dock_open(placement);
    let area = area.clone();
    button
        .ghost()
        .small()
        .selected(open)
        .on_click(move |_, window, cx| {
            area.update(cx, |area, cx| {
                // A zoomed panel covers the docks, so the toggle would show nothing.
                area.set_zoomed_out(window, cx);
                area.toggle_dock(placement, window, cx);
            });
        })
}
