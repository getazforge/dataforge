//! Changing the WHERE and ORDER BY fields from the grid: a click on a header, the menus
//! and the commands. The fields stay the one place that says what is applied.

use df_core::grid::clauses::{Comparison, Direction, Order, and_condition};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::*;

use super::GridPanel;
use super::column_menu::{Table, on_table};
use super::commands::{AddToOrder, ClearOrder, OrderByColumn};
use super::delegate::{GridDelegate, Source, Status};
use super::views::option;
use crate::popup::{menu_icon, menu_item};

/// A change of the fields. Columns count as the server has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// The next direction of a column, alone or along with the rest of the order.
    Next {
        column: usize,
        add: bool,
    },
    /// This direction, or none.
    Order {
        column: usize,
        direction: Option<Direction>,
        add: bool,
    },
    ClearOrder,
    Filter {
        column: usize,
        comparison: Comparison,
        /// Empty for the null checks.
        value: String,
    },
}

impl GridDelegate {
    /// Whether what is shown can be ordered and filtered: a table of an engine with SQL.
    pub(super) fn can_order(&self) -> bool {
        matches!(self.source, Source::Table(_)) && self.order.is_some()
    }

    /// Has the panel change the fields.
    pub(super) fn ask(&mut self, ask: Ask, cx: &mut Context<TableState<Self>>) {
        self.ask = Some(ask);
        cx.notify();
    }

    /// The fields once `ask` is done; `Err` names the one that cannot be read to its end.
    fn changed(
        &self,
        ask: &Ask,
        filter: &str,
        order: &Order,
    ) -> Option<Result<(String, String), &'static str>> {
        let name = |column: usize| Some(self.schema.get(column)?.name.as_str());
        let ordered = |column, direction, add| {
            let text = match add {
                true => order.with(column, direction).ok_or("ORDER BY"),
                false => Ok(order.only(column, direction)),
            };
            text.map(|order| (filter.to_owned(), order))
        };
        Some(match ask {
            Ask::Next { column, add } => {
                let column = name(*column)?;
                ordered(column, order.next(column, *add), *add)
            }
            Ask::Order {
                column,
                direction,
                add,
            } => ordered(name(*column)?, *direction, *add),
            Ask::ClearOrder => Ok((filter.to_owned(), String::new())),
            Ask::Filter {
                column,
                comparison,
                value,
            } => {
                let column = self.schema.get(*column)?;
                and_condition(self.engine, filter, column, *comparison, value)
                    .map(|filter| (filter, order.text().to_owned()))
                    .ok_or("WHERE")
            }
        })
    }
}

impl GridPanel {
    /// Has the headers show what the ORDER BY field says.
    pub(super) fn follow_order(&mut self, cx: &mut Context<Self>) {
        let (_, text) = self.fields.clauses(cx);
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            let order = Order::read(delegate.engine, &text);
            if delegate.order != order {
                delegate.order = order;
                cx.notify();
            }
        });
    }

    /// Writes `ask` into the fields and applies them, as Enter in one of them does.
    pub(super) fn change_clauses(
        &mut self,
        ask: &Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (filter, _) = self.fields.clauses(cx);
        let delegate = self.table.read(cx).delegate();
        // The fields would say what is not applied.
        if !delegate.can_order() || !delegate.can_reload() {
            return;
        }
        let order = delegate.order.as_ref();
        match order.and_then(|order| delegate.changed(ask, &filter, order)) {
            Some(Ok((filter, order))) => {
                self.fields.set(&filter, &order, window, cx);
                self.apply_filter(cx);
            }
            Some(Err(field)) => {
                let error = format!("{field} is not complete");
                self.show_status(Status::Error(error), cx);
            }
            None => {}
        }
    }

    /// Handles the commands on the order where there is one to change.
    pub(super) fn on_order_commands(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        if !self.table.read(cx).delegate().can_order() {
            return grid;
        }
        grid.on_action(cx.listener(|this, _: &OrderByColumn, window, cx| {
            this.order_by_selected(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &AddToOrder, window, cx| {
            this.order_by_selected(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ClearOrder, window, cx| {
            this.change_clauses(&Ask::ClearOrder, window, cx);
        }))
    }

    /// What a click on the header of the selected column or cell does.
    fn order_by_selected(&mut self, add: bool, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let (TableSelection::Cell(_, position) | TableSelection::Column(position)) =
            table.selection()
        else {
            return;
        };
        if let Some(column) = table.delegate().layout.source(position) {
            self.change_clauses(&Ask::Next { column, add }, window, cx);
        }
    }
}

/// The direction of the column shown at `position`, with its place when there are several.
pub(super) fn order_mark(
    position: usize,
    delegate: &GridDelegate,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let order = delegate.order.as_ref().filter(|_| delegate.can_order())?;
    let column = delegate.schema.get(delegate.layout.source(position)?)?;
    let (place, direction) = order.of(&column.name)?;
    let (icon, name) = match direction {
        Direction::Ascending => (IconName::ArrowUp, "Ascending"),
        Direction::Descending => (IconName::ArrowDown, "Descending"),
    };
    let place = (order.len() > 1).then(|| place.to_string());
    let label = match &place {
        Some(place) => format!("{name} {place}"),
        None => name.to_owned(),
    };
    let color = cx.theme().primary;
    Some(
        h_flex()
            .id(SharedString::from(format!("order-{position}")))
            .test_support()
            .role(Role::Label)
            .aria_label(label)
            .flex_none()
            .ml_auto()
            .text_xs()
            .text_color(color)
            .child(Icon::new(icon).xsmall().text_color(color))
            .children(place),
    )
}

/// The item that asks for `ask`.
pub(super) fn asks(item: PopupMenuItem, table: &Table, ask: Ask) -> PopupMenuItem {
    on_table(item, table, move |table, _, cx| {
        table.update(cx, |state, cx| state.delegate_mut().ask(ask.clone(), cx));
    })
}

/// Adds what the header's click does, and clearing the order, to the header's menu.
pub(super) fn order_entries(
    menu: PopupMenu,
    column: usize,
    table: &Table,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let delegate = table.read(cx).delegate();
    let Some(order) = delegate.order.as_ref().filter(|_| delegate.can_order()) else {
        return menu;
    };
    let name = delegate.schema.get(column).map(|column| &column.name);
    let current = name.and_then(|name| Some(order.of(name)?.1));
    let alone = current.filter(|_| order.len() == 1);
    let is_empty = order.is_empty();
    let directions = move |menu: PopupMenu, table: &Table, add, current| {
        let ids = match add {
            false => ["order-ascending", "order-descending"],
            true => ["add-ascending", "add-descending"],
        };
        [
            (ids[0], "Ascending", Direction::Ascending),
            (ids[1], "Descending", Direction::Descending),
        ]
        .into_iter()
        .fold(menu, |menu, (id, title, direction)| {
            let ask = Ask::Order {
                column,
                direction: Some(direction),
                add,
            };
            menu.item(asks(option(id, title), table, ask).checked(current == Some(direction)))
        })
    };
    let icon = menu_icon(Some(IconName::ArrowUpDown));
    let (alone_table, added_table) = (table.clone(), table.clone());
    menu.separator()
        .submenu_with_icon(Some(icon), "Order by", window, cx, move |menu, _, _| {
            directions(menu, &alone_table, false, alone)
        })
        .submenu_with_icon(
            Some(menu_icon(None)),
            "Add to order",
            window,
            cx,
            move |menu, _, _| {
                let none = Ask::Order {
                    column,
                    direction: None,
                    add: true,
                };
                let none = asks(option("add-none", "None"), &added_table, none);
                directions(menu, &added_table, true, current).item(none.disabled(current.is_none()))
            },
        )
        .item(
            asks(
                menu_item("clear-order", "Clear order", None, None),
                table,
                Ask::ClearOrder,
            )
            .disabled(is_empty),
        )
}
