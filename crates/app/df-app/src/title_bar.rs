//! The bar at the top of the window: the main menu, the project, the toolbar and the
//! window's own buttons.

use gpui_kit::component::dock::DockArea;
use gpui_kit::component::h_flex;
use gpui_kit::component::{ActiveTheme, TITLE_BAR_HEIGHT, TitleBar};
use gpui_kit::*;

use crate::editor_area::EditorArea;
use crate::icons::project_badge;
use crate::main_menu::main_menu;
use crate::palette::PaletteHost;
use crate::saved_tabs::MayClose;
use crate::toolbar::{search, settings, toolbar};

/// The window without the system's title bar, except on macOS, whose buttons stay.
pub fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("dataforge".to_owned()),
        #[cfg(target_os = "linux")]
        icon: x11_icon(),
        ..TitleBar::window_options()
    }
}

/// The icon for X11; Wayland finds the desktop entry's by `app_id`.
#[cfg(target_os = "linux")]
fn x11_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    const PIXELS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window_icon.rgba"));
    // The build script writes a square, four bytes a pixel.
    let side = (PIXELS.len() / 4).isqrt() as u32;
    image::RgbaImage::from_raw(side, side, PIXELS.to_vec()).map(Into::into)
}

/// Whether the system draws a title bar of its own above the window's content, as an
/// X11 window manager does without a compositor.
pub fn system_draws_title(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server)
}

/// The close button asks `may_close` first, as the system does when it closes the window.
pub fn title_bar(
    project: &SharedString,
    palette: &Entity<PaletteHost>,
    dock_area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    may_close: Option<MayClose>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let side = || h_flex().flex_1().min_w_0().h_full().gap_1();
    let end = side()
        .justify_end()
        .pr_1()
        .child(search(palette))
        .child(settings(editors));
    if system_draws_title(window) {
        // The system's bar names the project and moves the window: this is a toolbar.
        return h_flex()
            .flex_none()
            .h(TITLE_BAR_HEIGHT)
            .pl_2()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .child(side().child(main_menu(palette, Empty.into_any_element())))
            .child(toolbar(dock_area, editors, cx))
            .child(end)
            .into_any_element();
    }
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
        .child(end)
        .into_any_element()
}

fn project_name(project: &SharedString, cx: &App) -> AnyElement {
    h_flex()
        .gap_2()
        .px_1()
        .text_sm()
        .child(project_badge(project, cx))
        .child(project.clone())
        .into_any_element()
}
