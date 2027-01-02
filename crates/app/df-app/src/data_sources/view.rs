//! How the window looks: the list (see `list`) on the left, the form (see `sections`) or the engine
//! picker on the right, over the buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::connection_test::{Test, Tested};
use super::picker::PICKER_WIDTH;
use super::{Applied, ApplyRequested, DataSourcesPanel, LeaveRequested};
use crate::form_layout::line;
use crate::icons::icon_button;
use crate::windows::{CloseRequested, WindowView};

/// A longer error scrolls.
const OUTCOME_HEIGHT: Pixels = px(120.);

impl DataSourcesPanel {
    /// The picker while adding, or else the form of the data source shown.
    fn detail(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some((picker, _)) = &self.picker {
            return div()
                .p_3()
                .child(div().w(PICKER_WIDTH).child(picker.clone()))
                .into_any_element();
        }
        match self.shown_source() {
            Some(saved) => self.form(saved, cx),
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .children(self.session.is_ok().then_some("No data sources"))
                .into_any_element(),
        }
    }

    /// How the last thing done went.
    fn outcome(&self, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let refused = self.refused_property().filter(|why| !why.is_empty());
        let failure = self.session.as_ref().err().or(self.failure.as_ref());
        let failure = failure.or(refused.as_ref());
        let (id, text, color) = match (failure, &self.test) {
            (Some(failure), _) => ("source-error", failure.clone(), theme.danger),
            (None, Some(Test::Failed(error))) => {
                ("source-test-result", error.clone(), theme.danger)
            }
            (None, Some(Test::UnknownHost(_, key))) => {
                let text = format!("Unknown host key: {}", key.fingerprint());
                ("source-test-result", text.into(), theme.warning)
            }
            (None, Some(Test::Connected(server))) => {
                ("source-test-result", server.clone(), theme.success)
            }
            (None, Some(Test::Running(..)) | None) => return None,
        };
        let copy = (color == theme.danger).then(|| {
            let text = text.to_string();
            icon_button("source-copy-error", IconName::Copy, "Copy error").on_click(
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())),
            )
        });
        let text = line(id, text)
            .flex_initial()
            .min_w_0()
            .max_h(OUTCOME_HEIGHT)
            .overflow_y_scroll()
            .text_color(color);
        let outcome = h_flex().min_w_0().gap_1().child(text).children(copy);
        Some(outcome.into_any_element())
    }

    pub(super) fn is_testing(&self) -> bool {
        matches!(self.test, Some(Test::Running(..)))
    }

    /// Starts a test of that kind, and shows that it runs.
    pub(super) fn test_button(&self, tested: Tested, cx: &mut Context<Self>) -> Button {
        let (id, label) = match tested {
            Tested::Connection => ("source-test", "Test connection"),
            Tested::Tunnel => ("source-test-tunnel", "Test tunnel"),
        };
        Button::new(id)
            .outline()
            .small()
            .label(label)
            .loading(matches!(self.test, Some(Test::Running(running, _)) if running == tested))
            .on_click(cx.listener(move |this, _, window, cx| this.start_test(tested, window, cx)))
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editable = self.session.is_ok() && !self.has_refused_text() && self.picker.is_none();
        let testing = self.is_testing();
        let stop = testing.then(|| {
            Button::new("source-stop-test")
                .outline()
                .small()
                .label("Stop")
                .on_click(cx.listener(|this, _, _, cx| this.stop_test(cx)))
        });
        let trust = matches!(self.test, Some(Test::UnknownHost(..))).then(|| {
            Button::new("source-trust-host")
                .outline()
                .small()
                .label("Trust")
                .on_click(cx.listener(|this, _, window, cx| this.trust_host(window, cx)))
        });
        h_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                self.test_button(Tested::Connection, cx)
                    .disabled(testing || self.shown_source().is_none() || self.picker.is_some()),
            )
            .children(stop)
            .children(trust)
            .child(div().flex_1().min_w_0().children(self.outcome(cx)))
            .child(
                Button::new("source-revert")
                    .outline()
                    .small()
                    .label("Revert")
                    .disabled(!self.has_unsaved_changes())
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .child(
                Button::new("source-apply")
                    .outline()
                    .small()
                    .label("Apply")
                    .loading(self.is_applying())
                    .disabled(!self.can_apply())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ApplyRequested::Apply))),
            )
            .child(
                Button::new("source-ok")
                    .primary()
                    .small()
                    .label("OK")
                    .disabled(!editable)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ApplyRequested::Confirm))),
            )
    }
}

impl EventEmitter<CloseRequested> for DataSourcesPanel {}

impl EventEmitter<ApplyRequested> for DataSourcesPanel {}

impl EventEmitter<Applied> for DataSourcesPanel {}

impl EventEmitter<LeaveRequested> for DataSourcesPanel {}

impl Focusable for DataSourcesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl WindowView for DataSourcesPanel {
    const NAME: &'static str = "data_sources";
    const SIZE: Size<Pixels> = size(px(980.), px(650.));

    fn title(&self) -> SharedString {
        "Data sources".into()
    }
}

impl Render for DataSourcesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id("data-sources")
            .test_support()
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .items_start()
            .text_sm()
            .child(self.list(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("data-source-page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.detail(cx)),
                    )
                    .child(self.footer(cx)),
            )
            // What was typed or clicked now would not be kept.
            .when(self.is_applying(), |this| {
                this.capture_key_down(|_, _, cx| cx.stop_propagation())
                    .child(div().absolute().inset_0().occlude())
            })
    }
}
