//! The bar at the top of the window: the main menu, the project, the toolbar and the
//! window's own buttons.

use gpui_kit::component::dock::DockArea;
use gpui_kit::component::h_flex;
use gpui_kit::component::{ActiveTheme, TitleBar};
use gpui_kit::*;

use crate::editor_area::EditorArea;
use crate::icons::badge;
use crate::main_menu::main_menu;
use crate::palette::PaletteHost;
use crate::saved_tabs::MayClose;
use crate::toolbar::{settings, toolbar};

/// The window without the system's title bar, except on macOS, whose buttons stay.
pub fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("dataforge".to_owned()),
        ..TitleBar::window_options()
    }
}

/// The close button asks `may_close` first, as the system does when it closes the window.
pub fn title_bar(
    project: &SharedString,
    palette: &Entity<PaletteHost>,
    dock_area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    may_close: Option<MayClose>,
    cx: &App,
) -> impl IntoElement {
    let side = || h_flex().flex_1().min_w_0().h_full().gap_1();
    TitleBar::new()
        .pl_2()
        .bg(cx.theme().title_bar)
        .on_close_window(move |_, window, cx| {
            if may_close
                .as_ref()
                .is_none_or(|may_close| may_close(window, cx))
            {
                window.remove_window();
            }
        })
        .child(side().child(main_menu(palette, project_name(project, cx))))
        .child(toolbar(dock_area, editors, cx))
        .child(side().justify_end().pr_1().child(settings(editors)))
}

fn project_name(project: &SharedString, cx: &App) -> AnyElement {
    let initial: String = project
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    h_flex()
        .gap_2()
        .px_1()
        .text_sm()
        .child(badge(initial, cx.theme().primary))
        .child(project.clone())
        .into_any_element()
}
