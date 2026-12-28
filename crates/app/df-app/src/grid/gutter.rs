//! The row numbers at the grid's left edge, and the colour of a row that waits to be
//! inserted or deleted. The table's own margin there is too narrow for a number, so each
//! row makes room for one before it.

use gpui_kit::component::table::{TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::delegate::{GridDelegate, Source};
use super::rows::Place;

const DIGIT: f32 = 7.5;
const PADDING: f32 = 10.;
/// Digits there is room for even when no number has them, so that the first pages read
/// do not move the columns.
const MIN_DIGITS: usize = 4;
/// How strongly a pending change colours what it changes.
pub(super) const TINT: f32 = 0.18;

impl GridDelegate {
    pub(super) fn gutter(&self, cx: &App) -> Pixels {
        let digits = self.rows_count(cx).to_string().len().max(MIN_DIGITS);
        px(digits as f32 * DIGIT + PADDING)
    }

    /// The colour of the row's pending insert or delete.
    fn row_color(&self, row: usize, cx: &App) -> Option<Hsla> {
        if matches!(self.place(row), Place::New(_)) {
            Some(cx.theme().success)
        } else {
            self.is_deleted(row).then(|| cx.theme().danger)
        }
    }

    fn has_edits(&self, row: usize) -> bool {
        matches!(&self.source, Source::Table(pages)
            if (0..self.columns.len()).any(|column| pages.edit(row as u64, column).is_some()))
    }

    pub(super) fn numbered_row(
        &self,
        row: usize,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let width = self.gutter(cx);
        let tr = div().id(("row", row)).relative().pl(width);
        // The table also draws empty rows down to its lower edge.
        if row >= self.rows_count(cx) {
            return tr;
        }
        let theme = cx.theme();
        let change = self.row_color(row, cx);
        let number = change
            .or_else(|| self.has_edits(row).then_some(theme.warning))
            .unwrap_or(theme.muted_foreground.opacity(0.7));
        tr.when_some(change, |tr, color| tr.bg(color.opacity(TINT)))
            .child(
                h_flex()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(width)
                    .justify_end()
                    .bg(theme.table_head)
                    .text_xs()
                    .text_color(number)
                    .child((row + 1).to_string()),
            )
    }
}
