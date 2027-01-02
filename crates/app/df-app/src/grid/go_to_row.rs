//! Going to a row of the open table by its number, asked for in a dialog that stays until
//! the row is there or the server says it is not.

use df_core::keymap::Action;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::TableState;
use gpui_kit::*;
use tokio::sync::oneshot;

use super::GridPanel;
use super::column_menu::{Table, on_table};
use super::commands::GoToRow;
use super::delegate::{Count, GridDelegate};
use super::navigate::{Going, go_on};
use crate::layouts::prompt::{self, PromptView};
use crate::popup::{MENU_WIDTH, after_menu, menu_item};
use crate::preferences;

/// A row typed in the prompt.
#[derive(Debug)]
pub(super) struct Asked {
    /// Counted from zero.
    pub row: u64,
    /// Whether its first cell is to be selected too.
    select: bool,
    answer: oneshot::Sender<Result<(), String>>,
}

impl Asked {
    /// The prompt was closed, or asks for another row.
    pub fn is_cancelled(&self) -> bool {
        self.answer.is_closed()
    }

    pub fn refuse(self, why: String) {
        // Nobody listens once the prompt is closed.
        let _ = self.answer.send(Err(why));
    }

    /// The move ends at `row`, the last one where there are fewer than asked for.
    pub fn arrive(
        self,
        state: &mut TableState<GridDelegate>,
        row: usize,
        cx: &mut Context<TableState<GridDelegate>>,
    ) {
        if self.select {
            state.set_selected_cell(row, 0, cx);
            state.scroll_to_col(0, cx);
        }
        let _ = self.answer.send(Ok(()));
    }
}

impl GridDelegate {
    fn can_go_to_row(&self) -> bool {
        self.known_rows() > 0 && !self.is_applying() && self.editor.is_none()
    }

    /// The 0-based row that `typed` asks for: the last one past the end, if it was counted.
    fn row_typed(&self, typed: &str) -> Result<u64, String> {
        let number = typed.trim().parse().ok().filter(|&number: &u64| number > 0);
        let number = number.ok_or("Enter a row number from 1")?;
        let number = match self.count {
            Count::Total(total) => number.min(total.max(self.known_rows() as u64)),
            Count::Unknown | Count::Running => number,
        };
        Ok(number - 1)
    }
}

/// Adds the command to the menu of a cell.
pub(super) fn row_entry(menu: PopupMenu, table: &Table, cx: &App) -> PopupMenu {
    let keys = preferences::keymap(cx).shortcut(Action::GoToRow);
    let item = menu_item("go-to-row", "Go to row…", Some(IconName::Hash), keys);
    let item = item.disabled(!table.read(cx).delegate().can_go_to_row());
    menu.min_w(MENU_WIDTH)
        .item(on_table(item, table, |_, window, cx| {
            after_menu(window, cx, |window, cx| {
                window.dispatch_action(Box::new(GoToRow), cx);
            });
        }))
}

impl GridPanel {
    /// Handles the command while there are rows to go to.
    pub(super) fn on_go_to_row(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        if !self.table.read(cx).delegate().can_go_to_row() {
            return grid;
        }
        grid.on_action(cx.listener(|this, _: &GoToRow, window, cx| this.ask_row(window, cx)))
    }

    fn ask_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| PromptView::name("", "Go", window, cx).labelled("Row"));
        let go = |this: &mut Self, typed: &str, cx: &mut Context<Self>| {
            let answer = this.go_to_row(typed, cx);
            async move {
                // Another window can have the rows read again.
                let lost = |_| Err("The rows were read again".to_owned());
                answer?.await.unwrap_or_else(lost)
            }
        };
        self.row_prompt = Some(prompt::ask_and_wait("Go to row", &view, window, cx, go));
    }

    fn go_to_row(
        &mut self,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> Result<oneshot::Receiver<Result<(), String>>, String> {
        let select = !self.hides_selection();
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            let row = delegate.row_typed(typed)?;
            if !delegate.can_go_to_row() {
                return Err("The rows are being read".to_owned());
            }
            let (answer, arrived) = oneshot::channel();
            delegate.going = Some(Going::Asked(Asked {
                row,
                select,
                answer,
            }));
            go_on(state, cx);
            Ok(arrived)
        })
    }
}
