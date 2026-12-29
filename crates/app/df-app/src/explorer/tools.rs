//! The buttons above the tree, and the filter they open.

use df_core::connection::search_engines;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{AddDataSourceRequested, ExplorerPanel};
use crate::engine_icon::engine_icon;
use crate::icons::icon_button;
use crate::popup::marked_item;

/// The field that filters the tree, while it is open.
pub(super) struct Filter {
    input: Entity<InputState>,
    _typed: Subscription,
}

impl ExplorerPanel {
    pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let connects = self.backend.source().is_ok();
        let buttons = self
            .key_tools(cx)
            .child(
                icon_button(
                    "explorer-collapse",
                    IconName::ChevronsDownUp,
                    "Collapse all",
                )
                .disabled(!connects)
                .on_click(
                    cx.listener(|this, _, _, cx| {
                        this.update_model(cx, |model| model.collapse_all())
                    }),
                ),
            )
            .child(
                icon_button("explorer-filter", IconName::Funnel, "Filter")
                    .disabled(!connects)
                    .selected(self.filter.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_filter(window, cx))),
            );
        let field = self.filter.as_ref().map(|filter| {
            div()
                .id("explorer-filter-field")
                .test_support()
                .px_2()
                .pb_1()
                .child(
                    Input::new(&filter.input)
                        .small()
                        .prefix(Icon::new(IconName::Search).xsmall())
                        .aria_label("Filter"),
                )
        });
        v_flex().flex_none().child(buttons).children(field)
    }

    /// The buttons that also serve a list of keys, which has its own search.
    pub(super) fn key_tools(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .flex_none()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .child(self.new_data_source(cx))
            .child(
                icon_button("explorer-refresh", IconName::RefreshCw, "Refresh all")
                    .disabled(self.backend.source().is_err())
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
            )
    }

    /// Asks which engine, as the tiles of an empty explorer do.
    fn new_data_source(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let button: Button = icon_button("explorer-add", IconName::Plus, "New data source");
        button.dropdown_menu(move |menu, _, _| {
            search_engines("").into_iter().fold(menu, |menu, driver| {
                let this = this.clone();
                let item = marked_item(driver.display_name(), move |cx| {
                    engine_icon(driver.engine, cx)
                });
                menu.item(item.on_click(move |_, _, cx| {
                    // The explorer is gone only while the window closes.
                    let _ = this.update(cx, |_, cx| cx.emit(AddDataSourceRequested(driver)));
                }))
            })
        })
    }

    /// Lists the schemas again, and the objects of those that were listed.
    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.list_schemas(cx);
        let listed: Vec<String> = self.listed().map(|(schema, _)| schema.to_owned()).collect();
        for schema in listed {
            self.list_schema(schema, cx);
        }
    }

    fn toggle_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            self.close_filter(cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                this.update_model(cx, |model| model.set_filter(&text));
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.filter = Some(Filter {
            input,
            _typed: typed,
        });
        cx.notify();
    }

    /// Shows the whole tree again.
    pub(super) fn close_filter(&mut self, cx: &mut Context<Self>) {
        if self.filter.take().is_some() {
            self.update_model(cx, |model| model.set_filter(""));
        }
    }
}
