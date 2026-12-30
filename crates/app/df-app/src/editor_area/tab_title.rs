//! How the editor area's tabs look: an icon, a name and its data source, and a close
//! button. The dock's own tabs offer neither the line under the shown tab nor, while the
//! area is locked, a close button.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::tab_menu::tab_row;

const GROUP: &str = "editor-tab";
const HEIGHT: Pixels = px(30.);
/// How much of the data source's colour is behind the title.
const TINT: f32 = 0.14;
/// The dock's padding on each side of a tab's title, which the line covers too.
const PADDING: Pixels = px(12.);

pub(crate) struct TabTitle {
    pub icon: AnyElement,
    pub name: SharedString,
    /// Shown in brackets after the name.
    pub source: Option<SharedString>,
    /// What the tab says about a session of its own.
    pub mark: Option<AnyElement>,
    /// The tab is the one its group shows.
    pub shown: bool,
    /// The data source's colour.
    pub tint: Option<Hsla>,
}

impl TabTitle {
    /// `close` runs when the close button `close_id` is clicked.
    pub fn render<P: Panel>(
        self,
        close_id: ElementId,
        close: fn(&mut Context<P>),
        cx: &mut Context<P>,
    ) -> impl IntoElement + use<P> {
        let theme = cx.theme();
        let (accent, muted) = (self.tint.unwrap_or(theme.primary), theme.muted_foreground);
        let close = Button::new(close_id)
            .icon(IconName::Close)
            .accessibility_label("Close")
            .xsmall()
            .ghost()
            .tab_stop(false)
            .on_click(cx.listener(move |_, _, _, cx| {
                // The click would otherwise also select the tab being closed.
                cx.stop_propagation();
                close(cx);
            }));
        let shown = self.shown;
        let row = tab_row(cx)
            .relative()
            .h(HEIGHT)
            .gap_1p5()
            .text_sm()
            .children(self.tint.map(|tint| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(-PADDING)
                    .right(-PADDING)
                    .bg(tint.opacity(TINT))
            }))
            .child(self.icon)
            .child(self.name)
            .children(
                self.source
                    .map(|source| div().text_color(muted).child(format!("[{source}]"))),
            )
            .children(self.mark)
            .child(
                div()
                    .when(!shown, |this| {
                        this.opacity(0.)
                            .group_hover(GROUP, |style| style.opacity(1.))
                    })
                    .child(close),
            )
            .when(shown, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(-PADDING)
                        .right(-PADDING)
                        .h(px(2.))
                        .bg(accent),
                )
            });
        // A lone tab is given the whole width of the group.
        h_flex().group(GROUP).child(row)
    }
}
