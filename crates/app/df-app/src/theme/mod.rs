//! The app's colours. They are named once, in `assets/theme.json`, and every view reads
//! them from gpui-kit's theme.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::Duration;

use df_core::settings::{Density, ThemeChoice};
use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

use crate::preferences;

const THEMES: &str = include_str!("../../assets/theme.json");
const DARK: &str = "DataForge Dark";
const LIGHT: &str = "DataForge Light";

/// Clears the status bar.
const TOAST_MARGIN: Pixels = px(40.);

/// What the sizes of the views are drawn for.
const FONT_SIZE: f32 = 14.;

/// Every blink draws a frame, so the caret rests, visible, once nobody has typed or moved
/// it for a while.
const CARET_BLINK: CursorBlink =
    CursorBlink::blinking(Duration::from_millis(500)).with_idle_timeout(Duration::from_secs(10));

/// What the settings leave to the platform.
struct Platform {
    ui_font: SharedString,
    mono_font: SharedString,
    appearance: WindowAppearance,
}

impl Global for Platform {}

/// Installs the app's themes and shows the app as the settings of `config_dir` say.
pub fn init(config_dir: Option<&Path>, cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    #[expect(
        clippy::expect_used,
        reason = "the file is built into the app, and a test loads it"
    )]
    registry
        .load_themes_from_str(THEMES)
        .expect("the app's themes are valid");
    let [dark, light] = [DARK, LIGHT].map(|name| registry.themes()[name].clone());
    let theme = Theme::global_mut(cx);
    theme.dark_theme = dark;
    theme.light_theme = light;
    theme.cursor_blink = CARET_BLINK;
    // Toasts sit over the status bar, away from the toolbar and the tabs.
    theme.notification.placement = Anchor::BottomRight;
    theme.notification.margins.bottom = TOAST_MARGIN;
    let platform = Platform {
        ui_font: theme.font_family.clone(),
        mono_font: theme.mono_font_family.clone(),
        appearance: cx.window_appearance(),
    };
    cx.set_global(platform);
    preferences::init(config_dir, cx);
}

/// Has a theme that is the system's change with it.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    system_changed(window, cx);
    window.observe_window_appearance(system_changed).detach();
}

fn system_changed(window: &mut Window, cx: &mut App) {
    cx.global_mut::<Platform>().appearance = window.appearance();
    apply(cx);
}

/// Shows every window as the settings say.
pub fn apply(cx: &mut App) {
    let settings = preferences::get(cx).clone();
    let platform = cx.global::<Platform>();
    let mode = match settings.theme {
        ThemeChoice::System => platform.appearance.into(),
        ThemeChoice::Dark => ThemeMode::Dark,
        ThemeChoice::Light => ThemeMode::Light,
    };
    let ui_font = font_or(&settings.ui_font, &platform.ui_font);
    let mono_font = font_or(&settings.editor_font, &platform.mono_font);
    // First: it brings the font sizes of the theme's file back.
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = ui_font;
        theme.font_size = px(settings.ui_font_size as f32);
        theme.mono_font_family = mono_font;
        theme.mono_font_size = px(settings.editor_font_size as f32);
    });
}

/// Blinks the caret only while a window is active: an inactive one hides it, but its
/// timer would go on drawing frames.
pub fn blink_caret(cx: &mut App) {
    // Once no window is being updated, which could not be asked.
    cx.defer(|cx| {
        let active = cx.windows().into_iter().any(|window| {
            let active = window.update(cx, |_, window, _| window.is_window_active());
            active.unwrap_or(false)
        });
        Theme::update(cx, |theme| {
            theme.cursor_blink = if active {
                CARET_BLINK
            } else {
                CursorBlink::steady()
            };
        });
    });
}

/// The font the user typed the name of, or `default` when there is none.
fn font_or(typed: &str, default: &SharedString) -> SharedString {
    match typed.trim() {
        "" => default.clone(),
        name => name.to_owned().into(),
    }
}

/// The height of a row of a tree or a list, `comfortable` at the usual font size.
pub fn row_height(comfortable: Pixels, cx: &App) -> Pixels {
    let settings = preferences::get(cx);
    let compact = match settings.density {
        Density::Comfortable => 0.,
        Density::Compact => 4.,
    };
    let scale = settings.ui_font_size as f32 / FONT_SIZE;
    px((f32::from(comfortable) - compact) * scale).round()
}
