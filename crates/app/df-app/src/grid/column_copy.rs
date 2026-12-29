//! Copying a whole column: its values one per line, or as an SQL IN-list, from the
//! copy chord and the header's menu. Part of a column is never copied.

use df_core::export::to_in_list;
use df_core::grid::Value;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::copy::copy_item;
use super::delegate::{GridDelegate, Source};

impl GridDelegate {
    /// The column's values as the grid shows them; `None` without rows, or unless
    /// every row is held.
    pub(super) fn column_values(&self, column: usize) -> Option<Vec<Value>> {
        let rows = match &self.source {
            Source::Empty => return None,
            Source::Table(pages) if pages.has_more() => return None,
            Source::Table(pages) => pages.known_rows() as usize,
            Source::Result(rows) => rows.len(),
        };
        if rows == 0 {
            return None;
        }
        // A row of a dropped window makes the whole column `None`.
        (0..rows)
            .map(|row| self.shown_row(row)?.into_iter().nth(column))
            .collect()
    }
}

/// One value per line; NULL is an empty one.
pub(super) fn lines(values: &[Value]) -> String {
    values
        .iter()
        .flat_map(|value| [value.as_deref().unwrap_or_default(), "\n"])
        .collect()
}

/// The column's header, with the column's menu.
pub(super) fn header(
    column: usize,
    heading: Option<Stateful<Div>>,
    cx: &mut Context<TableState<GridDelegate>>,
) -> impl IntoElement + use<> {
    let table = cx.weak_entity();
    div()
        .id(SharedString::from(format!("column-{column}")))
        .test_support()
        .size_full()
        .children(heading)
        .context_menu(move |menu, _, cx| {
            let Some(table) = table.upgrade() else {
                return menu;
            };
            let delegate = table.read(cx).delegate();
            let values = delegate.column_values(column);
            let text = values.as_deref().map(lines);
            let list = values.and_then(|values| to_in_list(delegate.engine, &values));
            menu.item(entry("copy-column", "Copy", text)).item(entry(
                "copy-in-list",
                "Copy as SQL IN-list",
                list,
            ))
        })
}

/// A menu entry that copies `text`, disabled when there is none.
fn entry(id: &'static str, label: &'static str, text: Option<String>) -> PopupMenuItem {
    copy_item(id, label)
        .disabled(text.is_none())
        .on_click(move |_, _, cx| {
            if let Some(text) = &text {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
        })
}
