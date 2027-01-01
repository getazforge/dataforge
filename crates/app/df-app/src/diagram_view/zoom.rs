//! Making the diagram larger or smaller, from the toolbar and the keyboard.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex};
use gpui_kit::*;

use super::DiagramPanel;
use super::geometry::Layout;
use crate::icons::icon_button;
use crate::shortcuts::bind_keystroke;
use gpui_kit::assets::IconName;

actions!(diagram, [ZoomIn, ZoomOut, RealSize, Fit]);

pub(super) const CONTEXT: &str = "Diagram";
const STEP: f32 = 1.25;

pub fn bind_keys(cx: &mut App) {
    // Where "+" has a key of its own, and where it shares the one of "=".
    for keystroke in ["secondary-+", "secondary-="] {
        bind_keystroke(keystroke, ZoomIn, CONTEXT, cx);
    }
    bind_keystroke("secondary--", ZoomOut, CONTEXT, cx);
    bind_keystroke("secondary-0", RealSize, CONTEXT, cx);
    bind_keystroke("secondary-9", Fit, CONTEXT, cx);
}

impl DiagramPanel {
    fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let size = self.canvas.size;
        let middle = point(size.width / 2., size.height / 2.);
        self.camera.zoom_to(zoom, middle);
        cx.notify();
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.zoom_to(self.camera.zoom() * STEP, cx);
    }

    fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.zoom_to(self.camera.zoom() / STEP, cx);
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        let content = self.diagram().map(Layout::of);
        if let Some(content) = content.and_then(|layout| layout.bounds()) {
            self.camera.fit(content, self.canvas.size);
            cx.notify();
        }
    }

    pub(super) fn on_zoom_keys(view: Div, cx: &mut Context<Self>) -> Div {
        view.on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_in(cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_out(cx)))
            .on_action(cx.listener(|this, _: &RealSize, _, cx| this.zoom_to(1., cx)))
            .on_action(cx.listener(|this, _: &Fit, _, cx| this.fit(cx)))
    }

    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let drawn = self.diagram().is_some();
        let keys = Some(CONTEXT);
        let percent = format!("{:.0}%", self.camera.zoom() * 100.);
        h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                icon_button("diagram-zoom-out", IconName::ZoomOut, "Zoom out")
                    .tooltip_with_action("Zoom out", &ZoomOut, keys)
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_out(cx))),
            )
            .child(
                Button::new("diagram-real-size")
                    .label(percent)
                    .tooltip_with_action("Real size", &RealSize, keys)
                    .ghost()
                    .small()
                    .w(px(52.))
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_to(1., cx))),
            )
            .child(
                icon_button("diagram-zoom-in", IconName::ZoomIn, "Zoom in")
                    .tooltip_with_action("Zoom in", &ZoomIn, keys)
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_in(cx))),
            )
            .child(
                icon_button("diagram-fit", IconName::Fullscreen, "Fit")
                    .tooltip_with_action("Fit", &Fit, keys)
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
            )
    }
}
