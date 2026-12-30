//! How the designer tab looks: the tree beside the form, the script below them and the
//! two buttons at the bottom.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{DesignerEvent, Reading, TableDesigner};
use crate::dialog::message;
use crate::editor_area::{TabTitle, tab_list};
use crate::form_layout::{PAGE_WIDTH, script_block};

const PANEL_NAME: &str = "TableDesigner";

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
        v_flex()
            .flex_none()
            .items_start()
            .gap_1()
            .child(toggle)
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
                        .child(div().max_w(PAGE_WIDTH).child(form)),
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

impl BasePanel for TableDesigner {
    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.shown = active;
        cx.notify();
    }

    fn panel_name(&self) -> &'static str {
        PANEL_NAME
    }

    fn dump(&self, _: &App) -> PanelState {
        PanelState::new(PANEL_NAME)
    }
}

impl Panel for TableDesigner {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = match self.reading {
            Reading::Done if !self.draft.is_existing() => IconName::Grid2x2Plus,
            _ => IconName::Pencil,
        };
        let title = TabTitle {
            icon: Icon::new(icon).small().into_any_element(),
            name: self.name(),
            source: Some(self.backend.source_name().into()),
            mark: None,
            shown: self.shown,
            tint: None,
        };
        let id = ElementId::from(("close-designer", cx.entity_id()));
        title.render(id, |cx| cx.emit(DesignerEvent::CloseRequested), cx)
    }

    /// The tree and its border reach the edges.
    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}
