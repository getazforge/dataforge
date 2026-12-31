use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::component::{Disableable, Selectable, h_flex};
use gpui_kit::*;

use crate::editor_area::{EditorArea, PaneCommand, PanesAvailable};
use crate::icons::icon_button;
use crate::palette::PaletteHost;
use crate::windows::Windows;

/// The middle of the title bar: the editor actions and a toggle for each dock.
pub fn toolbar(
    area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    windows: &Entity<Windows>,
    cx: &App,
) -> impl IntoElement {
    let panes = editors.read(cx).panes(cx);
    h_flex()
        .flex_none()
        .gap_1()
        .child(new_console(editors))
        .child(data_sources(windows))
        .child(split(
            icon_button("split-right", IconName::Columns2, "Split right"),
            PaneCommand::SplitRight,
            editors,
            panes,
        ))
        .child(split(
            icon_button("split-down", IconName::Rows2, "Split down"),
            PaneCommand::SplitDown,
            editors,
            panes,
        ))
        .child(toggle(
            icon_button("toggle-explorer", IconName::PanelLeft, "Explorer"),
            DockPlacement::Left,
            area,
            cx,
        ))
        .child(toggle(
            icon_button("toggle-output", IconName::PanelBottom, "Output"),
            DockPlacement::Bottom,
            area,
            cx,
        ))
}

fn new_console(editors: &Entity<EditorArea>) -> Button {
    let editors = editors.clone();
    icon_button("new-console", IconName::Plus, "New console").on_click(move |_, window, cx| {
        editors.update(cx, |editors, cx| editors.open_console(window, cx));
    })
}

fn data_sources(windows: &Entity<Windows>) -> Button {
    let windows = windows.clone();
    icon_button("open-data-sources", IconName::Database, "Data sources").on_click(
        move |_, _, cx| {
            windows.update(cx, |windows, cx| windows.open_data_sources(cx));
        },
    )
}

pub fn search(palette: &Entity<PaletteHost>) -> Button {
    let palette = palette.clone();
    icon_button("search", IconName::Search, "Find action").on_click(move |_, window, cx| {
        palette.update(cx, |palette, cx| palette.open("", window, cx));
    })
}

pub fn settings(windows: &Entity<Windows>) -> Button {
    let windows = windows.clone();
    icon_button("open-settings", IconName::Settings, "Settings").on_click(move |_, _, cx| {
        windows.update(cx, |windows, cx| windows.open_settings(cx));
    })
}

fn split(
    button: Button,
    command: PaneCommand,
    editors: &Entity<EditorArea>,
    panes: PanesAvailable,
) -> Button {
    let editors = editors.clone();
    let enabled = panes.accepts(command);
    button.disabled(!enabled).on_click(move |_, window, cx| {
        editors.update(cx, |editors, cx| editors.run_in_panes(command, window, cx));
    })
}

/// Makes `button` open and close a dock, pressed while it is open.
pub fn toggle(
    button: Button,
    placement: DockPlacement,
    area: &Entity<DockArea>,
    cx: &App,
) -> Button {
    let open = area.read(cx).is_dock_open(placement);
    let area = area.clone();
    button.selected(open).on_click(move |_, window, cx| {
        area.update(cx, |area, cx| {
            // A zoomed panel covers the docks, so the toggle would show nothing.
            area.set_zoomed_out(window, cx);
            area.toggle_dock(placement, window, cx);
        });
    })
}
