//! The rows a compare found different: added, removed and changed, each tinted, and a
//! changed cell with what it was and what it is.

use df_core::compare::data::{Change, DataDiff, DiffRow};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::grid::TINT;

const NULL: &str = "<null>";

pub struct DiffView {
    title: SharedString,
    table: Entity<TableState<Differences>>,
}

struct Differences {
    diff: DataDiff,
}

impl DiffView {
    pub fn new(title: String, diff: DataDiff, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| TableState::new(Differences { diff }, window, cx));
        Self {
            title: title.into(),
            table,
        }
    }

    pub fn title(&self) -> SharedString {
        self.title.clone()
    }

    /// `2 added`, `1 removed`, `3 changed`, `10 same`, and what could not be compared.
    fn summary(diff: &DataDiff) -> Vec<String> {
        let mut parts = vec![
            format!("{} added", diff.added),
            format!("{} removed", diff.removed),
            format!("{} changed", diff.changed),
            format!("{} same", diff.unchanged),
        ];
        if diff.partial {
            parts.push("loaded rows only".to_owned());
        }
        let total = diff.added + diff.removed + diff.changed;
        if total > diff.rows.len() as u64 {
            parts.push(format!("first {} shown", diff.rows.len()));
        }
        for (side, columns) in [("left", &diff.only_left), ("right", &diff.only_right)] {
            if !columns.is_empty() {
                parts.push(format!("only {side}: {}", columns.join(", ")));
            }
        }
        parts
    }
}

impl Render for DiffView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let diff = &self.table.read(cx).delegate().diff;
        let summary = Self::summary(diff);
        let text = summary.join(" · ");
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .id("diff-summary")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(text)
                    .flex_none()
                    .gap_3()
                    .px_2()
                    .py_0p5()
                    .text_sm()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .children(summary),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).small()),
            )
    }
}

/// What a cell shows; a changed one as what it was and what it is.
fn cell(row: &DiffRow, column: usize) -> String {
    let text = |values: &[Option<String>]| {
        let value = values.get(column).and_then(Option::as_deref);
        value.unwrap_or(NULL).to_owned()
    };
    if row.differing.contains(&column) {
        format!("{} → {}", text(&row.before), text(&row.values))
    } else {
        text(&row.values)
    }
}

impl TableDelegate for Differences {
    fn columns_count(&self, _: &App) -> usize {
        self.diff.columns.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.diff.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let column = match col_ix.checked_sub(1) {
            None => Column::new("change", "Change").width(px(90.)),
            Some(ix) => {
                let name = self.diff.columns[ix].clone();
                Column::new(name.clone(), name).width(px(160.))
            }
        };
        column.movable(false)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.diff.rows.get(row_ix) else {
            return Empty.into_any_element();
        };
        let theme = cx.theme();
        let (name, color) = match row.change {
            Change::Added => ("Added", theme.success),
            Change::Removed => ("Removed", theme.danger),
            Change::Changed => ("Changed", theme.warning),
        };
        let (text, tinted) = match col_ix.checked_sub(1) {
            None => (name.to_owned(), true),
            // A changed row is tinted only where it differs.
            Some(column) => {
                let whole = row.change != Change::Changed;
                (cell(row, column), whole || row.differing.contains(&column))
            }
        };
        let cell = div().size_full().truncate().child(text);
        if tinted {
            cell.bg(color.opacity(TINT)).into_any_element()
        } else {
            cell.into_any_element()
        }
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let row = self.diff.rows.get(row_ix);
        match (row, col_ix.checked_sub(1)) {
            (Some(row), Some(column)) => cell(row, column),
            _ => String::new(),
        }
    }
}
