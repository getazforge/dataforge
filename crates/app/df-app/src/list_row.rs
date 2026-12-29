//! The rows to choose from while no project or no data source is open: a badge, a name
//! and, muted at the far side, a detail.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::*;

const HEIGHT: Pixels = px(28.);

pub fn list_row(
    id: impl Into<ElementId>,
    badge: impl IntoElement,
    name: impl Into<SharedString>,
    detail: Option<SharedString>,
    cx: &App,
) -> Button {
    let name = name.into();
    let label = match &detail {
        Some(detail) => format!("{name}, {detail}").into(),
        None => name.clone(),
    };
    Button::new(id)
        .ghost()
        .w_full()
        .h(HEIGHT)
        .px_2()
        .accessibility_label(label)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .text_sm()
                .child(badge)
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children(detail.map(|detail| {
                    div()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail)
                })),
        )
}

/// What the rows under it are.
pub fn list_heading(title: &'static str, cx: &App) -> Div {
    div()
        .px_2()
        .pb_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(title)
}
