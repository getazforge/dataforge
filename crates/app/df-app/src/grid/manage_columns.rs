//! The list of a grid's columns, to show and hide them, in a dialog over the window.

use df_core::workspace::ColumnLayout;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::input::Escape;
use gpui_kit::component::table::TableState;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::GridPanel;
use super::delegate::GridDelegate;
use super::editor::focus_cells;
use super::layout::lay_out;
use crate::popup;

const LIST_HEIGHT: Pixels = px(360.);

struct ColumnList {
    table: Entity<TableState<GridDelegate>>,
    state: Entity<CommandState>,
    _observe_table: Subscription,
}

/// Opens the list of the table's columns. The focus goes back to the table.
pub(super) fn open(table: &Entity<TableState<GridDelegate>>, window: &mut Window, cx: &mut App) {
    table.update(cx, |state, cx| focus_cells(state, window, cx));
    let list = cx.new(|cx| ColumnList {
        table: table.clone(),
        state: cx.new(|cx| CommandState::new(window, cx)),
        _observe_table: cx.observe(table, |_, _, cx| cx.notify()),
    });
    popup::open_search(&list, window, cx);
}

/// Lays the columns out as the server has them.
pub(super) fn reset(
    state: &mut TableState<GridDelegate>,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let count = state.delegate().columns.len();
    lay_out(state, |layout| *layout = ColumnLayout::new(count), cx);
}

impl GridPanel {
    pub(super) fn manage_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open(&self.table, window, cx);
    }
}

impl ColumnList {
    /// Shows or hides the `row`th column listed.
    fn toggle(&mut self, row: usize, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            let laid = state.delegate().layout.columns().nth(row).copied();
            if let Some(laid) = laid {
                let toggle = |layout: &mut ColumnLayout| {
                    layout.set_hidden(laid.source, !laid.hidden);
                };
                lay_out(state, toggle, cx);
            }
        });
    }

    fn items(&self, cx: &App) -> Vec<CommandItem> {
        let delegate = self.table.read(cx).delegate();
        let layout = &delegate.layout;
        let item = |laid: &df_core::workspace::LaidColumn| {
            let column = delegate.schema.get(laid.source)?;
            let name = SharedString::from(column.name.clone());
            let type_name = SharedString::from(column.type_name.clone());
            let (hidden, pinned) = (laid.hidden, laid.pinned);
            // One column at least stays.
            let last = layout.shown() == [laid.source];
            let item = CommandItem::new().label(name.clone()).disabled(last);
            Some(item.child(move |_, cx| {
                let muted = cx.theme().muted_foreground;
                let mark = match hidden {
                    true => popup::list_icon(IconName::Square).text_color(muted),
                    false => popup::list_icon(IconName::SquareCheck).text_color(cx.theme().primary),
                };
                popup::list_row(Some(mark))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(muted)
                            .child(type_name.clone()),
                    )
                    .children(pinned.then(|| {
                        let pin = popup::list_icon(IconName::Pin).text_color(muted);
                        div().ml_auto().child(pin)
                    }))
            }))
        };
        layout.columns().filter_map(item).collect()
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let layout = &self.table.read(cx).delegate().layout;
        let (shown, all) = (layout.shown().len(), layout.columns().count());
        let visible = format!("{shown} of {all} visible");
        let show_all = Button::new("show-all-columns")
            .label("Show all")
            .small()
            .disabled(shown == all)
            .on_click(cx.listener(|this, _, _, cx| {
                this.table
                    .update(cx, |state, cx| lay_out(state, ColumnLayout::show_all, cx));
            }));
        let reset_all = Button::new("reset-all-columns")
            .label("Reset")
            .small()
            .disabled(layout.is_default())
            .on_click(cx.listener(|this, _, _, cx| this.table.update(cx, reset)));
        h_flex()
            .gap_2()
            .p_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("columns-visible")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(visible.clone())
                    .flex_1()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(visible),
            )
            .child(show_all)
            .child(reset_all)
    }
}

impl Focusable for ColumnList {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for ColumnList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = cx.entity().downgrade();
        let command = Command::new(&self.state)
            .bordered(false)
            .max_h(LIST_HEIGHT)
            .placeholder("Search")
            .items(self.items(cx))
            .on_confirm(move |index, _, cx| {
                // The list is gone only once its dialog closed.
                let _ = list.update(cx, |list, cx| list.toggle(index.row, cx));
            });
        v_flex()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            // Escape closes at once, where the list alone would first clear the search.
            .capture_action(cx.listener(|_, _: &Escape, window, cx| {
                cx.stop_propagation();
                window.close_dialog(cx);
            }))
            .child(command)
            .child(self.footer(cx))
    }
}
