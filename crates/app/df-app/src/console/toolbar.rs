//! The row of buttons above the console's editor.

use df_core::TxState;
use df_core::plan::can_analyze;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::ConsolePanel;
use super::transaction::{DISCONNECTED, tx_tag};
use crate::icons::icon_button;

/// Between groups of buttons.
pub(crate) fn divider(cx: &App) -> impl IntoElement + use<> {
    div().mx_1().h_4().w_px().bg(cx.theme().border)
}

impl ConsolePanel {
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.theme().primary;
        let danger = cx.theme().danger;
        let running = self.running;
        h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                icon_button("run", IconName::Play, "Run")
                    .icon(Icon::new(IconName::Play).text_color(accent))
                    .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))),
            )
            .child(
                icon_button("run-script", IconName::FastForward, "Run script").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.editor.focus_handle(cx).focus(window, cx);
                        this.run_script(window, cx);
                    }),
                ),
            )
            .children(self.takes_sql().then(|| {
                icon_button("explain", IconName::ListTree, "Explain")
                    .on_click(cx.listener(|this, _, window, cx| this.explain(window, cx)))
            }))
            .children(can_analyze(self.engine()).then(|| {
                icon_button("explain-analyzed", IconName::Hourglass, "Explain Analyzed")
                    .on_click(cx.listener(|this, _, window, cx| this.explain_analyzed(window, cx)))
            }))
            .child(
                icon_button("stop", IconName::Square, "Stop")
                    .icon(Icon::new(IconName::Square).when(running, |icon| icon.text_color(danger)))
                    .disabled(!running)
                    .on_click(cx.listener(|this, _, _, _| this.stop())),
            )
            .child(divider(cx))
            .child(self.source_menu(cx))
            .children(self.disconnected.then(|| {
                div()
                    .id("console-disconnected")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(DISCONNECTED)
                    .child(tx_tag(TxState::Idle, DISCONNECTED.into()))
            }))
            .when(self.takes_sql(), |bar| {
                bar.child(self.transaction_controls(cx))
            })
    }
}
