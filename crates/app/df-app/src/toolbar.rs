use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, Placement, Selectable, Sizable, h_flex,
};
use gpui_kit::*;

use crate::editor_area::EditorArea;

/// The row above the docks: the editor actions and a toggle for each dock.
pub fn toolbar(
    area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    cx: &App,
) -> impl IntoElement {
    let can_split = editors.read(cx).can_split(cx);
    h_flex()
        .justify_center()
        .gap_1()
        .py_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(new_console(editors))
        .child(data_sources(editors))
        .child(settings(editors))
        .child(split(
            Button::new("split-right").label("Split right"),
            Placement::Right,
            editors,
            can_split,
        ))
        .child(split(
            Button::new("split-down").label("Split down"),
            Placement::Bottom,
            editors,
            can_split,
        ))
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

fn new_console(editors: &Entity<EditorArea>) -> Button {
    let editors = editors.clone();
    Button::new("new-console")
        .icon(IconName::Plus)
        .tooltip("New console")
        .ghost()
        .small()
        .on_click(move |_, window, cx| {
            editors.update(cx, |editors, cx| editors.open_console(window, cx));
        })
}

fn data_sources(editors: &Entity<EditorArea>) -> Button {
    let editors = editors.clone();
    Button::new("open-data-sources")
        .label("Data sources")
        .ghost()
        .small()
        .on_click(move |_, window, cx| {
            editors.update(cx, |editors, cx| editors.open_data_sources(window, cx));
        })
}

fn settings(editors: &Entity<EditorArea>) -> Button {
    let editors = editors.clone();
    Button::new("open-settings")
        .label("Settings")
        .ghost()
        .small()
        .on_click(move |_, window, cx| {
            editors.update(cx, |editors, cx| editors.open_settings(window, cx));
        })
}

fn split(
    button: Button,
    placement: Placement,
    editors: &Entity<EditorArea>,
    enabled: bool,
) -> Button {
    let editors = editors.clone();
    button
        .ghost()
        .small()
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            editors.update(cx, |editors, cx| editors.split(placement, window, cx));
        })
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
