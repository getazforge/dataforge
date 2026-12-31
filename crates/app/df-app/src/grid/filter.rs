//! The WHERE and ORDER BY fields of an open table. Enter in either one applies both.

use df_driver_api::Engine;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;

use super::GridPanel;

pub struct FilterFields {
    filter: Entity<InputState>,
    order: Entity<InputState>,
    _enter: [Subscription; 2],
}

impl FilterFields {
    pub fn new(window: &mut Window, cx: &mut Context<GridPanel>) -> Self {
        let [filter, order] = [(); 2].map(|()| cx.new(|cx| InputState::new(window, cx)));
        let enter = [&filter, &order].map(|input| {
            cx.subscribe(
                input,
                |panel: &mut GridPanel, _, event: &InputEvent, cx| match event {
                    InputEvent::PressEnter { .. } => panel.apply_filter(cx),
                    InputEvent::Change => panel.follow_order(cx),
                    _ => {}
                },
            )
        });
        Self {
            filter,
            order,
            _enter: enter,
        }
    }

    /// The WHERE and the ORDER BY as typed.
    pub fn clauses(&self, cx: &App) -> (SharedString, SharedString) {
        (self.filter.read(cx).value(), self.order.read(cx).value())
    }

    /// Shows `filter` and `order`, which may be nothing.
    pub fn set(&self, filter: &str, order: &str, window: &mut Window, cx: &mut App) {
        for (input, text) in [(&self.filter, filter), (&self.order, order)] {
            input.update(cx, |input, cx| {
                input.set_value(text.to_owned(), window, cx);
            });
        }
    }

    pub fn render(&self, engine: Engine, cx: &App) -> impl IntoElement {
        let (filter, order) = match engine {
            Engine::MongoDb => ("Filter", "Sort"),
            _ => ("WHERE", "ORDER BY"),
        };
        let border = cx.theme().border;
        h_flex()
            .flex_none()
            .border_b_1()
            .border_color(border)
            .child(field("grid-where", filter, &self.filter, cx))
            .child(
                field("grid-order", order, &self.order, cx)
                    .border_l_1()
                    .border_color(border),
            )
    }
}

fn field(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement + ParentElement + Styled {
    let prefix = div().text_color(cx.theme().muted_foreground).child(label);
    div()
        .id(id)
        .test_support()
        .flex_1()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(cx.theme().mono_font_size)
        .child(
            Input::new(state)
                .small()
                .appearance(false)
                .prefix(prefix)
                .aria_label(label),
        )
}
