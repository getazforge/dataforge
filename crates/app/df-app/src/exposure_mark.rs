//! The open padlock of a data source whose connection is not protected.

use df_core::connection::Exposure;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::*;

use crate::form_layout::line;

fn name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::NotEncrypted => "Not encrypted",
        Exposure::CertificateNotChecked => "Certificate not checked",
    }
}

fn icon(cx: &App) -> Icon {
    Icon::new(IconName::LockOpen)
        .xsmall()
        .text_color(cx.theme().warning)
}

/// The padlock alone, named by its tooltip.
pub fn mark(exposure: Exposure, cx: &App) -> impl IntoElement + use<> {
    let name = name(exposure);
    div()
        .id("source-exposure")
        .test_support()
        .role(Role::Label)
        .aria_label(name)
        .flex_none()
        .pl_1()
        .child(icon(cx))
        .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
}

/// The padlock with its name beside it.
pub fn named_mark(exposure: Exposure, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .gap_1()
        .child(icon(cx))
        .child(line("source-ssl-exposure", name(exposure).into()))
}
