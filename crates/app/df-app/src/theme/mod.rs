//! The app's colours. They are named once, in `assets/theme.json`, and every view reads
//! them from gpui-kit's theme.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::Duration;
use std::{fs, io};

use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

const THEMES: &str = include_str!("../../assets/theme.json");
const DARK: &str = "DataForge Dark";
const LIGHT: &str = "DataForge Light";

/// Clears the status bar.
const TOAST_MARGIN: Pixels = px(40.);

/// The file of the configuration folder that holds the chosen mode.
const FILE: &str = "theme";

/// Every blink draws a frame, so the caret rests, visible, once nobody has typed or moved
/// it for a while.
const CARET_BLINK: CursorBlink =
    CursorBlink::blinking(Duration::from_millis(500)).with_idle_timeout(Duration::from_secs(10));

/// Installs the app's themes and shows the one chosen last, or else the dark one.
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
    Theme::change(saved(config_dir), None, cx);
}

/// Shows `mode` in every window, once it is saved for the next start.
pub fn choose(mode: ThemeMode, config_dir: &Path, cx: &mut App) -> io::Result<()> {
    fs::create_dir_all(config_dir)?;
    fs::write(config_dir.join(FILE), mode.name())?;
    Theme::change(mode, None, cx);
    Ok(())
}

/// Blinks the caret only while the window is active: an inactive one hides it, but its
/// timer would go on drawing frames.
pub fn blink_caret(window_active: bool, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.cursor_blink = if window_active {
            CARET_BLINK
        } else {
            CursorBlink::steady()
        };
    });
}

fn saved(config_dir: Option<&Path>) -> ThemeMode {
    let name = config_dir.and_then(|folder| fs::read_to_string(folder.join(FILE)).ok());
    match name {
        Some(name) if name.trim() == ThemeMode::Light.name() => ThemeMode::Light,
        _ => ThemeMode::Dark,
    }
}
