//! The row of buttons above the grid: where it stands in the rows, what can be done
//! with them, and what became of the last request.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex};
use gpui_kit::*;

use super::GridPanel;
use super::delegate::{Count, Status};
use super::export::formats;
use super::navigate::{GoTo, go};
use crate::console::divider;
use crate::icons::icon_button;

const PAGE_SIZES: [usize; 4] = [100, 200, 500, 1000];

impl GridPanel {
    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_table = self.table.read(cx).delegate().table_rows().is_some();
        let bar = h_flex()
            .flex_none()
            .gap_0p5()
            .px_1p5()
            .py_0p5()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border);
        let bar = if is_table {
            bar.children(self.paging(cx))
                .child(divider(cx))
                .children(self.row_controls(cx))
                .child(divider(cx))
                .children(self.pending_controls(cx))
        } else {
            bar.children(self.result_rows(cx))
        };
        bar.child(self.status(cx))
            .children(is_table.then(|| self.filter_toggle(cx)))
            .children(
                self.has_columns(cx)
                    .then(|| {
                        [
                            self.columns_control(cx).into_any_element(),
                            self.record_toggle(cx).into_any_element(),
                            self.views_control(cx).into_any_element(),
                        ]
                    })
                    .into_iter()
                    .flatten(),
            )
            .child(self.export_control(cx))
    }

    /// First, previous, the rows of this page of how many, next, last and the page size.
    fn paging(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let delegate = self.table.read(cx).delegate();
        let page = delegate.page_rows();
        let can_go = |to| (to, delegate.can_go(to));
        let [start, previous, next, last] =
            [GoTo::First, GoTo::Previous, GoTo::Next, GoTo::Last].map(can_go);
        let first = if page.is_empty() { 0 } else { page.start + 1 };
        let of = match (delegate.count, delegate.table_rows()) {
            (Count::Total(total), _) => total.to_string(),
            (_, Some((known, true))) => format!("{known}+"),
            (_, rows) => rows.map_or(0, |(known, _)| known).to_string(),
        };
        let range = format!("{first}–{}", page.end);
        let text = format!("{range} of {of}");
        let rows = h_flex()
            .id("grid-rows")
            .test_support()
            .role(Role::Label)
            .aria_label(text)
            .px_1()
            .gap_1()
            .child(range)
            .child(self.total(of, cx));
        let page_size = self.page_size(cx).into_any_element();
        let step = |id, icon, name, (to, enabled): (GoTo, bool)| {
            icon_button(id, icon, name)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.table.update(cx, |state, cx| go(state, to, cx));
                }))
                .into_any_element()
        };
        vec![
            step("page-first", IconName::ChevronFirst, "First page", start),
            step(
                "page-previous",
                IconName::ChevronLeft,
                "Previous page",
                previous,
            ),
            rows.into_any_element(),
            step("page-next", IconName::ChevronRight, "Next page", next),
            step("page-last", IconName::ChevronLast, "Last page", last),
            page_size,
        ]
    }

    /// The number of rows; while it is unknown a click counts them, and the count that
    /// runs can be stopped.
    fn total(&self, of: String, cx: &mut Context<Self>) -> AnyElement {
        let delegate = self.table.read(cx).delegate();
        let muted = cx.theme().muted_foreground;
        let of = format!("of {of}");
        match (delegate.count, delegate.table_rows()) {
            (Count::Running, _) => h_flex()
                .gap_1()
                .child(div().text_color(muted).child(of))
                .child(
                    icon_button("stop-count", IconName::Square, "Stop counting")
                        .xsmall()
                        .icon(Icon::new(IconName::Square).text_color(cx.theme().danger))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.table.read(cx).delegate().stop_count();
                        })),
                )
                .into_any_element(),
            (Count::Unknown, Some((_, true))) => Button::new("count-rows")
                .label(of)
                .tooltip("Count rows")
                .ghost()
                .small()
                .compact()
                .disabled(delegate.is_applying())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.table.update(cx, |state, cx| {
                        state.delegate_mut().count_rows(cx);
                    });
                }))
                .into_any_element(),
            _ => div().text_color(muted).child(of).into_any_element(),
        }
    }

    fn page_size(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let delegate = self.table.read(cx).delegate();
        let current = delegate.page_size;
        let table = self.table.clone();
        Button::new("page-size")
            .label(current.to_string())
            .tooltip("Page size")
            .dropdown_caret(true)
            .ghost()
            .small()
            // The table is opened again, which would drop what waits.
            .disabled(!delegate.can_reload() || delegate.pending > 0)
            .dropdown_menu(move |menu, _, _| {
                let mut sizes = PAGE_SIZES.to_vec();
                // The settings take any size.
                if !sizes.contains(&current) {
                    sizes.push(current);
                    sizes.sort_unstable();
                }
                sizes.into_iter().fold(menu, |menu, size| {
                    let table = table.clone();
                    let item = PopupMenuItem::new(size.to_string()).checked(size == current);
                    menu.item(item.on_click(move |_, _, cx| {
                        table.update(cx, |state, cx| {
                            state.delegate_mut().resize_pages(size, cx);
                        });
                    }))
                })
            })
    }

    fn row_controls(&self, cx: &mut Context<Self>) -> [Button; 3] {
        let table = self.table.read(cx);
        let delegate = table.delegate();
        let deletable = delegate.deletion(table.selection()).is_some();
        [
            icon_button("reload-rows", IconName::RefreshCw, "Refresh")
                .disabled(!delegate.can_reload())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.table
                        .update(cx, |state, cx| state.delegate_mut().reload(cx));
                })),
            icon_button("add-row", IconName::Plus, "Add row")
                .on_click(cx.listener(|this, _, window, cx| this.add_row(window, cx))),
            icon_button("delete-row", IconName::Minus, "Delete row")
                .disabled(!deletable)
                .on_click(cx.listener(|this, _, window, cx| this.delete_row(window, cx))),
        ]
    }

    /// The buttons that show, send or drop what waits, and how much does.
    fn pending_controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let table = self.table.read(cx);
        let pending = table.delegate().pending;
        let none = pending == 0;
        let revertible = table.delegate().can_revert(table.selection());
        let theme = cx.theme();
        let submit = Icon::new(IconName::Check);
        let submit = if none {
            submit
        } else {
            submit.text_color(theme.success)
        };
        let count = div().px_1().text_color(theme.warning);
        let mut controls = vec![
            icon_button("preview-changes", IconName::Eye, "Preview changes")
                .disabled(none)
                .on_click(cx.listener(|this, _, window, cx| this.preview(window, cx)))
                .into_any_element(),
            icon_button("submit-changes", IconName::Check, "Submit")
                .icon(submit)
                .disabled(none)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                .into_any_element(),
            icon_button("revert-selected", IconName::Undo2, "Revert selected")
                .disabled(none || !revertible)
                .on_click(cx.listener(|this, _, window, cx| this.revert_selected(window, cx)))
                .into_any_element(),
            icon_button("revert-changes", IconName::ListRestart, "Revert all")
                .disabled(none)
                .on_click(cx.listener(|this, _, window, cx| this.revert(window, cx)))
                .into_any_element(),
        ];
        if !none {
            let text = format!("{pending} pending");
            controls.push(count.child(label("grid-pending", text)).into_any_element());
        }
        controls
    }

    /// How many rows a console's result holds.
    fn result_rows(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let rows = self.table.read(cx).delegate().result_len()?;
        let text = format!("{rows} {}", if rows == 1 { "row" } else { "rows" });
        Some(div().px_1().child(label("grid-rows", text)))
    }

    /// What runs or what the last request said, in the room between the buttons. A
    /// failure has a line of its own; see [`Self::failure`].
    fn status(&self, cx: &App) -> impl IntoElement + use<> {
        let text = match &self.table.read(cx).delegate().status {
            Status::Idle(text) => Some(text.clone()),
            Status::Busy(action) if action.is_empty() => Some(String::new()),
            Status::Busy(action) => Some(format!("{action}…")),
            Status::Error(_) => None,
        };
        div()
            .flex_1()
            .min_w_0()
            .px_1()
            .text_color(cx.theme().muted_foreground)
            .children(text.map(|text| label("grid-status", text).truncate()))
    }

    /// Why the last request failed. A server's error is long, so it wraps.
    pub(super) fn failure(&self, cx: &App) -> Option<AnyElement> {
        let Status::Error(message) = &self.table.read(cx).delegate().status else {
            return None;
        };
        let danger = cx.theme().danger;
        let line = label("grid-status", message.clone())
            .flex_none()
            .px_3()
            .py_1()
            .text_sm()
            .text_color(danger)
            .bg(danger.opacity(0.1));
        Some(line.into_any_element())
    }

    fn filter_toggle(&self, cx: &mut Context<Self>) -> Button {
        let (filter, order) = &self.table.read(cx).delegate().clauses;
        let icon = Icon::new(IconName::Funnel);
        // Also while its fields are hidden, a filter says that it holds rows back.
        let icon = if filter.is_empty() && order.is_empty() {
            icon
        } else {
            icon.text_color(cx.theme().primary)
        };
        icon_button("filter-rows", IconName::Funnel, "Filter")
            .icon(icon)
            .selected(self.fields_shown)
            .on_click(cx.listener(|this, _, _, cx| {
                this.fields_shown = !this.fields_shown;
                cx.notify();
            }))
    }

    fn columns_control(&self, cx: &mut Context<Self>) -> Button {
        let delegate = self.table.read(cx).delegate();
        let icon = Icon::new(IconName::Columns3);
        // As the filter's does for rows, it says that columns are held back.
        let icon = if delegate.layout.shown().len() == delegate.columns.len() {
            icon
        } else {
            icon.text_color(cx.theme().primary)
        };
        icon_button("columns", IconName::Columns3, "Manage columns")
            .icon(icon)
            .on_click(cx.listener(|this, _, window, cx| this.manage_columns(window, cx)))
    }

    fn export_control(&self, cx: &mut Context<Self>) -> AnyElement {
        let delegate = self.table.read(cx).delegate();
        if delegate.exporting.is_some() {
            return icon_button("stop-export", IconName::Square, "Stop exporting")
                .icon(Icon::new(IconName::Square).text_color(cx.theme().danger))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.table.read(cx).delegate().stop_export();
                }))
                .into_any_element();
        }
        let engine = delegate.engine;
        let panel = cx.weak_entity();
        icon_button("export-rows", IconName::Upload, "Export")
            .disabled(!delegate.can_export())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                formats(engine, cx)
                    .into_iter()
                    .fold(menu, |menu, (name, format)| {
                        let panel = panel.clone();
                        menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
                            // The panel is gone only with its window.
                            let _ = panel.update(cx, |panel, cx| panel.export(format.clone(), cx));
                        }))
                    })
            })
            .into_any_element()
    }
}

pub(super) fn label(
    id: &'static str,
    text: String,
) -> impl IntoElement + Styled + StatefulInteractiveElement {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}
