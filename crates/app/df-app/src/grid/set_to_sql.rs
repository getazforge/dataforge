//! The cell menu's commands that set the selected cells to their column's default or to an
//! SQL expression, as pending edits.

use df_core::grid::Staged;
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::*;

use super::column_menu::{Table, on_table};
use super::delegate::{GridDelegate, Source};
use super::paste::{Wording, refuse};
use super::range::Area;
use crate::backend::Place;
use crate::layouts::prompt::{self, PromptView};
use crate::popup::{after_menu, menu_item};

const SETTING: Wording = ("editing", "Nothing changed");
const EXPRESSION: &str = "SQL expression";

impl GridDelegate {
    /// What the menu of the cell `at` sets: the cells selected with it, or it alone. `None`
    /// over several columns, and where they cannot change now.
    fn settable(&self, at: (usize, usize), selection: TableSelection) -> Option<Area> {
        let Source::Table(pages) = &self.source else {
            return None;
        };
        let whole = selection == TableSelection::Column(at.1);
        if !self.takes_paste() || (whole && pages.has_more()) {
            return None;
        }
        self.editable(at.0, at.1)?;
        let selected = if whole {
            self.selected_area(selection, self.row_count(), self.layout.shown().len())
        } else {
            self.range(selection)
        };
        let area = selected.filter(|area| area.holds(at));
        let area = area.unwrap_or_else(|| Area::between(at, at));
        (area.columns.len() == 1).then_some(area)
    }

    fn set_cells(
        &mut self,
        area: Area,
        value: &Staged,
        cx: &mut Context<TableState<Self>>,
    ) -> Result<(), SharedString> {
        let rows = self.cells_to_set(area.rows, area.columns, |_, _| Some(value.clone()))?;
        if !rows.is_empty() {
            self.send_cells(rows, SETTING, cx);
        }
        Ok(())
    }
}

/// Adds the commands to the menu of the cell `at`, by its row and position.
pub(super) fn set_entries(
    menu: PopupMenu,
    at: (usize, usize),
    table: &Table,
    cx: &App,
) -> PopupMenu {
    let state = table.read(cx);
    let delegate = state.delegate();
    if !matches!(delegate.source, Source::Table(_)) || delegate.engine == Engine::MongoDb {
        return menu;
    }
    let area = delegate.settable(at, state.selection());
    // The rows the server holds come first.
    let first = area.as_ref().map_or(at.0, |area| area.rows.start);
    let all_new = matches!(delegate.place(first), Place::New(_));
    let defaults = all_new || Staged::Default.applies_to(delegate.engine);

    let item = menu_item("set-default", "Set to default", None, None).disabled(area.is_none());
    let to_set = area.clone();
    let to_default = on_table(item, table, move |table, _, cx| {
        let Some(area) = to_set.clone() else { return };
        table.update(cx, |state, cx| {
            let set = state.delegate_mut().set_cells(area, &Staged::Default, cx);
            if let Err(why) = set {
                refuse(SETTING, why, cx);
            }
        });
    });
    let icon = Some(IconName::SquareFunction);
    let item = menu_item("set-expression", "SQL expression…", icon, None).disabled(area.is_none());
    let to_expression = on_table(item, table, move |table, window, cx| {
        let (Some(area), table) = (area.clone(), table.clone()) else {
            return;
        };
        after_menu(window, cx, move |window, cx| {
            table.update(cx, |state, cx| ask(state, at, area, window, cx));
        });
    });
    let menu = menu.separator();
    let menu = if defaults {
        menu.item(to_default)
    } else {
        menu
    };
    menu.item(to_expression)
}

/// Asks for the expression of the cells of `area`, from the one that the cell `at` has.
fn ask(
    state: &mut TableState<GridDelegate>,
    at: (usize, usize),
    area: Area,
    window: &mut Window,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate();
    let opened = delegate.opened;
    let cell = delegate.editable(at.0, at.1);
    let current = match cell.as_ref().and_then(|cell| delegate.staged(cell)) {
        Some(Staged::Expression(sql)) => sql.clone(),
        _ => String::new(),
    };
    let view = cx.new(|cx| PromptView::name(&current, "Set", window, cx).labelled(EXPRESSION));
    let set = move |state: &mut TableState<GridDelegate>, sql: &str, cx: &mut Context<_>| {
        let delegate = state.delegate_mut();
        if sql.trim().is_empty() {
            return Err("Write an expression".into());
        }
        // Another window can have the source read again.
        if delegate.opened != opened {
            return Err("The table was opened again".into());
        }
        delegate.set_cells(area.clone(), &Staged::Expression(sql.to_owned()), cx)
    };
    let asked = prompt::ask(EXPRESSION, &view, window, cx, set);
    state.delegate_mut().expression = Some(asked);
}
