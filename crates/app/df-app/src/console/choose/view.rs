//! How the list looks, and the keys it takes from the editor.

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::input::{EditorState, Enter, Escape, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::console::ConsolePanel;
use crate::output::log::first_line;

const WIDTH: Pixels = px(360.);

impl ConsolePanel {
    /// `pane`, with the list and its keys if it was opened in `view`.
    pub(in crate::console) fn with_choice(
        &self,
        pane: Div,
        view: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(choice) = self.choice.as_ref().filter(|choice| choice.view == *view) else {
            return pane;
        };
        let (chosen, mono) = (cx.theme().accent, cx.theme().mono_font_family.clone());
        let rows = choice.statements.iter().enumerate().map(|(row, (_, sql))| {
            let title = SharedString::from(first_line(sql));
            div()
                .id(("statement-choice", row))
                .test_support()
                .role(Role::Label)
                .aria_label(title.clone())
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .truncate()
                .when(row == choice.highlighted, |this| this.bg(chosen))
                .child(title)
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.choice.as_ref().is_some_and(|c| c.highlighted != row) {
                        this.highlight_choice(row, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_choice(Some(row), None, window, cx);
                }))
        });
        let theme = cx.theme();
        let list = v_flex()
            .id("statement-choices")
            .occlude()
            .w(WIDTH)
            .p_1()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            .text_sm()
            .font_family(mono)
            .children(rows)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_choice(cx);
            }));
        let list = anchored().position(choice.at).snap_to_window().child(list);
        pane.capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
            cx.stop_propagation();
            this.step_choice(false, cx);
        }))
        .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
            cx.stop_propagation();
            this.step_choice(true, cx);
        }))
        .capture_action(cx.listener(|this, _: &Enter, window, cx| {
            cx.stop_propagation();
            this.take_choice(None, None, window, cx);
        }))
        .capture_action(cx.listener(|this, _: &Escape, _, cx| {
            cx.stop_propagation();
            this.leave_choice(cx);
        }))
        .child(deferred(list).with_priority(POPUP_PRIORITY))
    }
}
