//! The list of data sources: its tools, its rows, and the order they are put in.

use df_core::connection::SavedProfile;
use df_core::connection_form::SourceId;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Disableable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::DataSourcesPanel;
use crate::engine_icon::engine_icon;
use crate::form_layout::{list_pane, list_row};
use crate::icons::icon_button;
use crate::source_label::{color_name, dot, shade};

/// A row being dragged, which is also what follows the pointer.
#[derive(Clone)]
struct Dragged {
    id: SourceId,
    name: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .rounded_sm()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_sm()
            .child(self.name.clone())
    }
}

impl DataSourcesPanel {
    pub(super) fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let changes = self
            .session
            .as_ref()
            .map(|session| session.editor.changes());
        let changes = changes.unwrap_or_default();
        let rows: Vec<_> = self
            .session
            .iter()
            .flat_map(|session| session.editor.sources())
            .enumerate()
            .map(|(row, (id, saved))| {
                let changed = changes.iter().any(|change| change.id == id);
                self.source_row(row, id, saved, changed, cx)
            })
            .collect();
        list_pane("data-source-list", self.list_tools(cx), rows, cx)
    }

    fn list_tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.selected.is_some();
        let (above, below) = self.neighbours();
        h_flex()
            .gap_1()
            .child(
                icon_button("source-add", IconName::Plus, "Add")
                    .disabled(self.session.is_err())
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(
                icon_button("source-add-ddl", IconName::FileCode, "Add DDL data source")
                    .disabled(self.session.is_err())
                    .on_click(cx.listener(|this, _, window, cx| this.create_ddl(window, cx))),
            )
            .child(
                icon_button("source-delete", IconName::Minus, "Remove")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_delete(window, cx))),
            )
            .child(
                icon_button("source-duplicate", IconName::Copy, "Duplicate")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
            )
            .child(self.move_button("source-up", IconName::ArrowUp, "Move up", above, cx))
            .child(self.move_button("source-down", IconName::ArrowDown, "Move down", below, cx))
    }

    /// Puts the selected data source where `other` is.
    fn move_button(
        &self,
        id: &'static str,
        icon: IconName,
        name: &'static str,
        other: Option<SourceId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let places = self.selected.zip(other);
        icon_button(id, icon, name)
            .disabled(places.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some((selected, other)) = places {
                    this.move_source(selected, other, cx);
                }
            }))
    }

    fn source_row(
        &self,
        row: usize,
        id: SourceId,
        saved: &SavedProfile,
        changed: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let config = &saved.profile.config;
        let name = SharedString::from(config.name.clone());
        let content = h_flex()
            .gap_1p5()
            .child(engine_icon(config.engine, cx))
            .child(self.source_dot(row, id, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(changed, |this| this.text_color(cx.theme().info))
                    .child(name.clone()),
            );
        let dragged = Dragged {
            id,
            name: name.clone(),
        };
        let target = cx.theme().drop_target;
        div()
            .id(("data-source", row))
            .test_support()
            .role(Role::ListItem)
            .aria_label(name)
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<Dragged>(move |style, _, _, _| style.bg(target))
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.move_source(dragged.id, id, cx);
            }))
            .child(
                list_row(("data-source-item", row), self.selected == Some(id), cx)
                    .child(content)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select(Some(id), window, cx);
                    })),
            )
    }

    /// Without a colour it keeps its place, so that the names line up.
    fn source_dot(&self, row: usize, id: SourceId, cx: &App) -> AnyElement {
        let session = self.session.as_ref().ok();
        let label = session.and_then(|session| session.editor.label(id));
        match label.and_then(|label| label.color) {
            Some(color) => dot(shade(color, cx))
                .id(("data-source-color", row))
                .test_support()
                .role(Role::Image)
                .aria_label(color_name(color))
                .into_any_element(),
            None => dot(transparent_black()).into_any_element(),
        }
    }

    /// The data sources listed just above and below the selected one.
    fn neighbours(&self) -> (Option<SourceId>, Option<SourceId>) {
        let ids = self.ids();
        let Some(position) = ids.iter().position(|id| Some(*id) == self.selected) else {
            return (None, None);
        };
        let above = position.checked_sub(1).and_then(|above| ids.get(above));
        (above.copied(), ids.get(position + 1).copied())
    }

    fn move_source(&mut self, id: SourceId, other: SourceId, cx: &mut Context<Self>) {
        if let Ok(session) = &mut self.session {
            // Refused only when one of them left the list meanwhile.
            let _ = session.editor.move_to(id, other);
            self.failure = None;
            cx.notify();
        }
    }
}
