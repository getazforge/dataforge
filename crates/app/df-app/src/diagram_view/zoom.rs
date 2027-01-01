//! Making the diagram larger or smaller.

use gpui_kit::*;

use super::DiagramPanel;
use crate::shortcuts::bind_keystroke;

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
    pub(super) fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let size = self.canvas.size;
        let middle = point(size.width / 2., size.height / 2.);
        self.camera.zoom_to(zoom, middle);
        cx.notify();
    }

    pub(super) fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.zoom_to(self.camera.zoom() * STEP, cx);
    }

    pub(super) fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.zoom_to(self.camera.zoom() / STEP, cx);
    }

    pub(super) fn fit(&mut self, cx: &mut Context<Self>) {
        if let Some(content) = self.layout().and_then(|layout| layout.bounds()) {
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
}
