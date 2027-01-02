//! How the designer looks: the tree beside the form, the script below them and the
//! two buttons at the bottom.

use df_core::Part;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Node, Reading, TableDesigner};
use crate::dialog::message;
use crate::form_layout::{PAGE_WIDTH, script_block};
use crate::windows::WindowView;

impl Focusable for TableDesigner {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TableDesigner {
    fn preview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let icon = if self.preview_open {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let toggle = Button::new("designer-preview")
            .ghost()
            .small()
            .icon(icon)
            .label("Preview")
            .on_click(cx.listener(|this, _, _, cx| {
                this.preview_open = !this.preview_open;
                cx.notify();
            }));
        let script = self.preview_open.then(|| {
            let script = self.draft.script(self.engine);
            let text = script.map_or_else(
                |refusal| refusal.to_string(),
                |confirmation| confirmation.script().to_owned(),
            );
            script_block("designer-script", text, cx)
        });
        let open = Button::new("designer-open")
            .small()
            .label("Open in console")
            .disabled(!matches!(self.runnable(), Some(Ok(_))))
            .on_click(cx.listener(|this, _, _, cx| this.open_in_console(cx)));
        v_flex()
            .flex_none()
            .items_start()
            .gap_1()
            .child(h_flex().gap_2().child(toggle).child(open))
            .children(script.map(|script| div().w_full().child(script)))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .justify_end()
            .gap_2()
            .child(
                Button::new("designer-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .child(
                Button::new("designer-create")
                    .primary()
                    .label(if self.draft.is_existing() {
                        "Apply"
                    } else {
                        "Create"
                    })
                    .loading(self.running)
                    .disabled(!matches!(self.runnable(), Some(Ok(_))))
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            )
    }
}

impl Render for TableDesigner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unread = match &self.reading {
            Reading::Done => None,
            Reading::Loading(_) => Some(div().child("Loading…").into_any_element()),
            Reading::Failed(why) => {
                let color = cx.theme().danger;
                Some(message("designer-unread", why.clone(), color).into_any_element())
            }
        };
        if let Some(unread) = unread {
            return v_flex()
                .id("table-designer")
                .test_support()
                .track_focus(&self.focus_handle)
                .size_full()
                .p_3()
                .text_sm()
                .child(unread);
        }
        let (tree, form) = (self.tree(cx), self.form(cx));
        // The grid of the columns takes the width there is.
        let grid = self.selected == Node::Folder(Part::Column);
        let (preview, buttons) = (self.preview(cx), self.buttons(cx));
        let danger = cx.theme().danger;
        let border = cx.theme().border;
        let error = self
            .error
            .clone()
            .map(|error| message("designer-error", error, danger));
        v_flex()
            .id("table-designer")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .text_sm()
            .child(
                h_flex().flex_1().min_h_0().items_start().child(tree).child(
                    div()
                        .id("designer-form")
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .overflow_y_scroll()
                        .p_3()
                        .child(
                            div()
                                .map(|page| {
                                    if grid {
                                        page.size_full()
                                    } else {
                                        page.max_w(PAGE_WIDTH)
                                    }
                                })
                                .child(form),
                        ),
                ),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .p_3()
                    .border_t_1()
                    .border_color(border)
                    .child(preview)
                    .when_some(error, |footer, error| footer.child(error))
                    .child(buttons),
            )
    }
}

impl WindowView for TableDesigner {
    const NAME: &'static str = "table_designer";
    const SIZE: Size<Pixels> = size(px(960.), px(800.));

    fn title(&self) -> SharedString {
        format!("{} [{}]", self.name(), self.backend.source_name()).into()
    }

    fn take_focus(&self, window: &mut Window, cx: &mut App) {
        self.focus(window, cx);
    }
}
