//! A column's header with its menu: copying the column, laying it out and
//! ordering by it.

use df_core::export::to_in_list;
use df_core::keymap::Action;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::table::TableState;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::clauses::{Ask, order_entries, order_mark};
use super::column;
use super::column_copy::lines;
use super::copy::copy_item;
use super::delegate::GridDelegate;
use super::editor::focus_cells;
use super::layout::{fit_to_window, lay_out};
use super::manage_columns;
use crate::popup::{MENU_WIDTH, menu_item};
use crate::preferences;

pub(super) type Table = Entity<TableState<GridDelegate>>;

/// The header of the column shown at `position`.
pub(super) fn header(
    position: usize,
    delegate: &GridDelegate,
    cx: &mut Context<TableState<GridDelegate>>,
) -> impl IntoElement + use<> {
    let table = cx.weak_entity();
    let column = delegate.layout.source(position);
    let heading = column.and_then(|column| column::heading(column, delegate, cx));
    div()
        .id(SharedString::from(format!("column-{position}")))
        .test_support()
        .size_full()
        .children(heading.map(|heading| heading.children(order_mark(position, delegate, cx))))
        .when(delegate.can_order(), |header| {
            header.on_click(cx.listener(move |state, event: &ClickEvent, _, cx| {
                // Let go of where it was taken, a dragged header is not clicked.
                if let Some(column) = column.filter(|_| !cx.has_active_drag()) {
                    let add = event.modifiers().shift;
                    state.delegate_mut().ask(Ask::Next { column, add }, cx);
                }
            }))
        })
        .context_menu(move |menu, window, cx| match (table.upgrade(), column) {
            (Some(table), Some(column)) => {
                hold_tooltips(&table, cx);
                let menu = fill(menu, column, &table, cx);
                order_entries(menu, column, &table, window, cx)
            }
            _ => menu,
        })
}

/// Keeps the headers without tooltips until the menu being built is dismissed.
fn hold_tooltips(table: &Table, cx: &mut Context<PopupMenu>) {
    let menu = cx.entity();
    table.update(cx, |state, cx| {
        let closed = cx.subscribe(&menu, |state, _, _: &DismissEvent, cx| {
            state.delegate_mut().header_menu = None;
            cx.notify();
        });
        state.delegate_mut().header_menu = Some(closed);
        cx.notify();
    });
}

fn fill(menu: PopupMenu, column: usize, table: &Table, cx: &App) -> PopupMenu {
    let delegate = table.read(cx).delegate();
    let values = delegate.column_values(column);
    let text = values.as_deref().map(lines);
    let list = values.and_then(|values| to_in_list(delegate.engine, &values));
    let name = delegate
        .schema
        .get(column)
        .map(|column| column.name.clone());
    let layout = &delegate.layout;
    let laid = layout.column(column);
    let (pin, pin_title, pin_icon) = match laid.is_some_and(|laid| laid.pinned) {
        true => (false, "Unpin", IconName::PinOff),
        false => (true, "Pin", IconName::Pin),
    };
    let only = layout.shown().len() == 1;
    let manage = preferences::keymap(cx).shortcut(Action::ManageColumns);

    menu.min_w(MENU_WIDTH)
        .item(copy_entry("copy-column", "Copy", text))
        .item(copy_entry("copy-in-list", "Copy as SQL IN-list", list))
        .item(copy_entry("copy-column-name", "Copy column name", name))
        .separator()
        .item(on_table(
            menu_item("select-column", "Select column", None, None),
            table,
            move |table, _, cx| {
                table.update(cx, |state, cx| {
                    if let Some(position) = state.delegate().layout.position(column) {
                        state.set_selected_col(position, cx);
                    }
                });
            },
        ))
        .item(on_table(
            menu_item("pin-column", pin_title, Some(pin_icon), None),
            table,
            move |table, _, cx| {
                table.update(cx, |state, cx| {
                    lay_out(state, |layout| layout.set_pinned(column, pin), cx);
                });
            },
        ))
        .separator()
        .item(on_table(
            menu_item("hide-column", "Hide column", Some(IconName::EyeOff), None).disabled(only),
            table,
            move |table, _, cx| {
                table.update(cx, |state, cx| {
                    lay_out(state, |layout| layout.set_hidden(column, true), cx);
                });
            },
        ))
        .item(on_table(
            menu_item("hide-others", "Hide other columns", None, None).disabled(only),
            table,
            move |table, _, cx| {
                table.update(cx, |state, cx| {
                    lay_out(state, |layout| layout.show_only(column), cx);
                });
            },
        ))
        .item(on_table(
            menu_item(
                "manage-columns",
                "Manage columns",
                Some(IconName::Columns3),
                manage,
            ),
            table,
            manage_columns::open,
        ))
        .separator()
        .item(on_table(
            menu_item("fit-columns", "Fit columns to window", None, None),
            table,
            |table, _, cx| table.update(cx, fit_to_window),
        ))
        .item(on_table(
            menu_item(
                "reset-columns",
                "Reset columns",
                Some(IconName::RotateCcw),
                None,
            )
            .disabled(layout.is_default()),
            table,
            |table, _, cx| table.update(cx, manage_columns::reset),
        ))
}

/// The item doing `does` with the focus in the table, where the menu then leaves it.
pub(super) fn on_table(
    item: PopupMenuItem,
    table: &Table,
    does: impl Fn(&Table, &mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    let table = table.downgrade();
    item.on_click(move |_, window, cx| {
        if let Some(table) = table.upgrade() {
            table.update(cx, |state, cx| focus_cells(state, window, cx));
            does(&table, window, cx);
        }
    })
}

/// A menu entry that copies `text`, disabled when there is none.
fn copy_entry(id: &'static str, label: &'static str, text: Option<String>) -> PopupMenuItem {
    copy_item(id, label)
        .disabled(text.is_none())
        .on_click(move |_, _, cx| {
            if let Some(text) = &text {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
        })
}
