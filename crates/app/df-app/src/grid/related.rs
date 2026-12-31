//! Going from a cell to the rows that a foreign key ties to it: the one it points to, and
//! those that point to it.

use df_core::keymap::Action;
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::GridPanel;
use super::column_menu::{Table, on_table};
use super::commands::GoToRelated;
use super::delegate::GridDelegate;
use super::switch::{Switch, TableName};
use crate::popup::{MENU_WIDTH, menu_icon, menu_item};
use crate::preferences;

const TITLE: &str = "Go to related rows";

/// Rows to go to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    to: TableName,
    /// The columns that find them.
    found_by: String,
    filter: String,
}

impl GridDelegate {
    /// Reads which tables point to the open one. Without an answer the cells still lead to
    /// the rows they point to.
    pub(super) fn read_referencing(&mut self, cx: &mut Context<TableState<Self>>) {
        let Some(open) = &self.table_name else {
            return;
        };
        if self.engine == Engine::MongoDb {
            return;
        }
        let answer = self.backend.referencing(&open.schema, &open.table);
        let opened = self.opened;
        cx.spawn(async move |state, cx| {
            let Ok(found) = answer.await else {
                return Ok(());
            };
            state.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                if delegate.opened == opened {
                    delegate.related.extend(found);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// The rows tied to a cell of the open table, whose column counts as the server has it.
    fn targets(&self, row: usize, column: usize) -> Vec<Target> {
        let (Some(open), Some(column)) = (&self.table_name, self.schema.get(column)) else {
            return Vec::new();
        };
        let mut relations = self
            .related
            .iter()
            .filter(|relation| relation.is_on(&column.name))
            .peekable();
        if relations.peek().is_none() {
            return Vec::new();
        }
        let values: Option<Vec<_>> = (0..self.schema.len())
            .map(|column| Some(self.value(row, column)?.as_deref()))
            .collect();
        let Some(values) = values else {
            return Vec::new();
        };
        let mut targets = Vec::new();
        for relation in relations {
            // A NULL points to nothing.
            let Ok(filter) = relation.filter(self.engine, &self.schema, &values) else {
                continue;
            };
            let target = Target {
                to: TableName {
                    source: open.source.clone(),
                    schema: relation.schema.clone(),
                    table: relation.table.clone(),
                },
                found_by: relation.found_by().collect::<Vec<_>>().join(", "),
                filter,
            };
            // Two keys may say the same.
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        targets
    }
}

/// `item`, which goes to `target`.
fn goes(item: PopupMenuItem, target: Target, table: &Table) -> PopupMenuItem {
    on_table(item, table, move |table, _, cx| {
        let Target { to, filter, .. } = target.clone();
        table.update(cx, |state, cx| {
            state.delegate_mut().switch = Some(Switch::Filtered(to, filter));
            cx.notify();
        });
    })
}

/// Adds the targets to choose from, each by its table and the columns that find the rows.
fn list(menu: PopupMenu, targets: &[Target], table: &Table) -> PopupMenu {
    targets.iter().enumerate().fold(menu, |menu, (ix, target)| {
        let title = SharedString::from(format!("{} ({})", target.to, target.found_by));
        let name = title.clone();
        let item = PopupMenuItem::element(move |_, _| {
            div()
                .id(SharedString::from(format!("related-{ix}")))
                .test_support()
                .aria_label(title.clone())
                .child(title.clone())
        })
        .accessibility_label(name);
        menu.item(goes(item, target.clone(), table))
    })
}

/// Adds the command to the menu of a cell: an item for one target, a submenu for several.
pub(super) fn related_entry(
    menu: PopupMenu,
    (row, column): (usize, usize),
    table: &Table,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let targets = table.read(cx).delegate().targets(row, column);
    if targets.len() > 1 {
        let (icon, table) = (menu_icon(Some(IconName::Link2)), table.clone());
        return menu.submenu_with_icon(Some(icon), TITLE, window, cx, move |menu, _, _| {
            list(menu, &targets, &table)
        });
    }
    let keys = preferences::keymap(cx).shortcut(Action::GoToRelated);
    let item = menu_item("go-to-related", TITLE, Some(IconName::Link2), keys);
    menu.min_w(MENU_WIDTH)
        .item(match targets.into_iter().next() {
            Some(target) => goes(item, target, table),
            None => item.disabled(true),
        })
}

impl GridPanel {
    /// Handles the command where the selected cell has somewhere to go.
    pub(super) fn on_related(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        if self.related_to_selected(cx).is_none() {
            return grid;
        }
        grid.on_action(cx.listener(|this, _: &GoToRelated, window, cx| {
            this.go_to_related(window, cx);
        }))
    }

    /// The selected cell, by its row and position, with the rows tied to it.
    fn related_to_selected(&self, cx: &App) -> Option<((usize, usize), Vec<Target>)> {
        let table = self.table.read(cx);
        let (row, position) = table.selected_cell()?;
        let delegate = table.delegate();
        let targets = delegate.targets(row, delegate.layout.source(position)?);
        let free = delegate.editor.is_none() && !targets.is_empty();
        free.then_some(((row, position), targets))
    }

    fn go_to_related(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, targets)) = self.related_to_selected(cx) else {
            return;
        };
        if let [Target { to, filter, .. }] = &targets[..] {
            self.open_filtered(to.clone(), filter.clone(), cx);
            return;
        }
        let table = self.table.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, _| list(menu, &targets, &table));
        self.show_at_cell(at, menu, window, cx);
    }
}
