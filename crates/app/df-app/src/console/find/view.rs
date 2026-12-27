//! How the bar looks.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{CONTEXT, FindBar};
use crate::console::ConsolePanel;

const FIELD_WIDTH: Pixels = px(280.);

impl FindBar {
    pub(in crate::console) fn render(&self, cx: &mut Context<ConsolePanel>) -> impl IntoElement {
        let found = !self.matches.ranges.is_empty();
        let count = (!self.query.read(cx).value().is_empty()).then(|| {
            let current = self.matches.current.map_or(0, |at| at + 1);
            SharedString::from(format!("{current}/{}", self.matches.ranges.len()))
        });
        let find_row = h_flex()
            .gap_2()
            .child(Input::new(&self.query).small().w(FIELD_WIDTH))
            .child(
                Button::new("find-previous")
                    .tab_stop(false)
                    .icon(IconName::ChevronUp)
                    .xsmall()
                    .ghost()
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, _, cx| this.step_match(false, cx))),
            )
            .child(
                Button::new("find-next")
                    .tab_stop(false)
                    .icon(IconName::ChevronDown)
                    .xsmall()
                    .ghost()
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, _, cx| this.step_match(true, cx))),
            )
            .child(div().min_w_12().children(count.map(|count| {
                div()
                    .id("find-count")
                    .aria_label(count.clone())
                    .test_support()
                    .text_color(cx.theme().muted_foreground)
                    .child(count)
            })))
            .child(
                Button::new("find-close")
                    .tab_stop(false)
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_find(&Default::default(), window, cx)
                    })),
            );
        let replace_row = self.replacing.then(|| {
            h_flex()
                .gap_2()
                .child(Input::new(&self.replacement).small().w(FIELD_WIDTH))
                .child(
                    Button::new("replace-one")
                        .small()
                        .label("Replace")
                        .disabled(!found)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.replace_current(window, cx)),
                        ),
                )
                .child(
                    Button::new("replace-all")
                        .small()
                        .label("Replace All")
                        .disabled(!found)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });
        v_flex()
            .key_context(CONTEXT)
            .gap_1()
            .px_2()
            .py_1()
            .border_t_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(find_row)
            .children(replace_row)
    }
}
