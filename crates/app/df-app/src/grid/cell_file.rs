//! The cell menu's commands that load a file into the cell, as a pending edit, and save its
//! value to one.

use df_core::grid::cell_file;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::column::Holds;
use super::column_menu::{Table, on_table};
use super::delegate::{GridDelegate, Source};
use crate::notifications::notify;
use crate::popup::menu_item;
use crate::transfer::{self, Transfer};

/// Adds the commands to the menu of the cell `at`, by its row and position.
pub(super) fn file_entries(
    menu: PopupMenu,
    at: (usize, usize),
    table: &Table,
    cx: &App,
) -> PopupMenu {
    let delegate = table.read(cx).delegate();
    if !cell_file::supports(delegate.engine) {
        return menu;
    }
    let mut menu = menu.separator();
    if matches!(delegate.source, Source::Table(_)) {
        let can_load = delegate.editable(at.0, at.1).is_some();
        let icon = Some(IconName::Upload);
        let item = menu_item("load-cell", "Load from file…", icon, None).disabled(!can_load);
        menu = menu.item(on_table(item, table, move |table, _, cx| {
            table.update(cx, |state, cx| load(state, at, cx));
        }));
    }
    let can_save = delegate.saved(at).is_some();
    let item = menu_item("save-cell", "Save to file…", Some(IconName::Download), None);
    menu.item(on_table(
        item.disabled(!can_save),
        table,
        move |table, _, cx| {
            table.update(cx, |state, cx| save(state, at, cx));
        },
    ))
}

impl GridDelegate {
    /// The server's column of the cell `at` and its value; `None` for NULL, and for one that
    /// only the server will know or that was not read.
    fn saved(&self, (row, position): (usize, usize)) -> Option<(usize, &str)> {
        let column = self.layout.source(position)?;
        Some((column, self.value(row, column)?.as_deref()?))
    }
}

/// Asks for a file and stages what it has as the value of the cell.
fn load(
    state: &TableState<GridDelegate>,
    at: (usize, usize),
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate();
    let Some(cell) = delegate.editable(at.0, at.1) else {
        return;
    };
    let Some(column) = delegate.schema.get(cell.column) else {
        return;
    };
    let (engine, type_name) = (delegate.engine, column.type_name.clone());
    // A new row is known only by its place among the others, which any change may move.
    let shown = (delegate.generation, delegate.reads);
    let chosen = transfer::existing_file(Transfer::Load, cx);
    cx.spawn(async move |state, cx| {
        let Some(path) = chosen.await else {
            return;
        };
        let read = cx.background_spawn(async move { cell_file::load(&path, engine, &type_name) });
        let read = read.await.map_err(|err| err.to_string());
        // The grid may have been closed.
        let _ = state.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            let same = shown == (delegate.generation, delegate.reads) && delegate.takes_paste();
            let staged = match read {
                Ok(_) if !same => Err("The table changed while the file was chosen".to_owned()),
                read => read.map(|value| delegate.edit(cell, Some(value), cx)),
            };
            if let Err(why) = staged {
                notify(Transfer::Load.failed(why), cx);
            }
        });
    })
    .detach();
}

/// Asks for a file and writes the value of the cell to it, as it is now.
fn save(
    state: &TableState<GridDelegate>,
    at: (usize, usize),
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate();
    let Some((index, value)) = delegate.saved(at) else {
        return;
    };
    let Some(column) = delegate.schema.get(index) else {
        return;
    };
    let extension = match delegate.holds(index) {
        Holds::Bytes => "bin",
        _ => "txt",
    };
    let proposed = transfer::proposed_file(&column.name, extension);
    let (engine, type_name, value) = (delegate.engine, column.type_name.clone(), value.to_owned());
    let chosen = transfer::new_file(Transfer::Save, &proposed, cx);
    cx.spawn(async move |_, cx| {
        let Some(path) = chosen.await else {
            return;
        };
        let name = transfer::file_name(&path);
        let written =
            cx.background_spawn(async move { cell_file::save(&path, engine, &type_name, &value) });
        let notice = match written.await {
            Ok(()) => Transfer::Save.done(&name),
            Err(err) => Transfer::Save.failed(err.to_string()),
        };
        cx.update(|cx| notify(notice, cx));
    })
    .detach();
}
