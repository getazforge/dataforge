//! The About dialog: which version runs, and its licence.

use gpui_kit::component::{ActiveTheme, WindowExt, v_flex};
use gpui_kit::*;

use crate::dialog::message;

pub fn open(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let theme = cx.theme();
        dialog.title("About DataForge").child(
            v_flex()
                .gap_1()
                .child(message(
                    "about-version",
                    concat!("Version ", env!("CARGO_PKG_VERSION")).into(),
                    theme.foreground,
                ))
                .child(message(
                    "about-license",
                    env!("CARGO_PKG_LICENSE").into(),
                    theme.muted_foreground,
                )),
        )
    });
}
