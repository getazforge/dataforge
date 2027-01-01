//! The size of the diagram, what its cards show, a new note, the automatic layout, reading the
//! schema again and the export.

use df_core::Diagram;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, h_flex};
use gpui_kit::*;

use super::DiagramPanel;
use super::geometry::Shown;
use super::zoom::{CONTEXT, Fit, RealSize, ZoomIn, ZoomOut};
use crate::console::divider;
use crate::icons::icon_button;

impl DiagramPanel {
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let drawn = self.diagram().is_some();
        let keys = Some(CONTEXT);
        let percent = format!("{:.0}%", self.camera.zoom() * 100.);
        let toggles = [
            self.toggle(
                "diagram-keys",
                IconName::KeyRound,
                "Key columns",
                |it| &mut it.keys,
                cx,
            ),
            self.toggle(
                "diagram-others",
                IconName::Columns3,
                "Other columns",
                |it| &mut it.others,
                cx,
            ),
            self.toggle(
                "diagram-comments",
                IconName::MessageSquareText,
                "Comments",
                |it| &mut it.comments,
                cx,
            ),
        ];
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
            .child(divider(cx))
            .children(toggles)
            .child(divider(cx))
            .child(
                icon_button("diagram-add-note", IconName::StickyNote, "Add note")
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_note(this.canvas.center(), window, cx);
                    })),
            )
            .child(
                icon_button("diagram-layout", IconName::LayoutDashboard, "Layout")
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change(Diagram::arrange, cx);
                        this.fit(cx);
                    })),
            )
            .child(divider(cx))
            .child(
                icon_button("diagram-refresh", IconName::RefreshCw, "Refresh")
                    .loading(self.refreshing)
                    .disabled(!drawn || self.refreshing)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                icon_button("diagram-export", IconName::Upload, "Export as SVG")
                    .disabled(!drawn)
                    .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
            )
    }

    /// Shows or hides a part of every card.
    fn toggle(
        &self,
        id: &'static str,
        icon: IconName,
        name: &'static str,
        part: fn(&mut Shown) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut parts = self.parts;
        icon_button(id, icon, name)
            .selected(*part(&mut parts))
            .disabled(self.diagram().is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.drawn.take();
                let shown = part(&mut this.parts);
                *shown = !*shown;
                cx.notify();
            }))
    }
}
