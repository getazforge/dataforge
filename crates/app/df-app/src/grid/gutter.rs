//! The row numbers at the grid's left edge, and the colour of a row that waits to be
//! inserted or deleted. The table's own margin there is too narrow for a number, so each
//! row makes room for one before it.

use gpui_kit::component::table::{TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::delegate::{GridDelegate, Source};
use crate::backend::Place;

/// Of a digit at the usual font size of the window.
const DIGIT: f32 = 7.5;
const FONT_SIZE: f32 = 14.;
const PADDING: f32 = 10.;
/// Digits there is room for even when no number has them, so that the first pages read
/// do not move the columns.
const MIN_DIGITS: usize = 4;
/// How strongly a pending change colours what it changes.
pub(super) const TINT: f32 = 0.18;

impl GridDelegate {
    pub(super) fn gutter(&self, cx: &App) -> Pixels {
        let digits = self.rows_count(cx).to_string().len().max(MIN_DIGITS);
        let scale = f32::from(cx.theme().font_size) / FONT_SIZE;
        px(digits as f32 * DIGIT * scale + PADDING)
    }

    /// The colour of the row's pending insert or delete.
    pub(super) fn row_color(&self, row: usize, cx: &App) -> Option<Hsla> {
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

    /// The colour of the row's number, which tells its pending change.
    pub(super) fn number_color(&self, row: usize, cx: &App) -> Hsla {
        let theme = cx.theme();
        self.row_color(row, cx)
            .or_else(|| self.has_edits(row).then_some(theme.warning))
            .unwrap_or(theme.muted_foreground)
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
        let change = self.row_color(row, cx);
        let theme = cx.theme();
        let failure = self.failure_of(row).cloned();
        let (number, margin) = match failure {
            Some(_) => (theme.danger_foreground, theme.danger),
            None => (self.number_color(row, cx), theme.table_head),
        };
        tr.when_some(change, |tr, color| tr.bg(color.opacity(TINT)))
            .child(
                h_flex()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(width)
                    .justify_end()
                    .bg(margin)
                    .text_xs()
                    .text_color(number)
                    .child((row + 1).to_string())
                    .when_some(failure.clone(), |number, message| {
                        number.child(
                            div()
                                .id("failed-row")
                                .test_support()
                                .role(Role::Alert)
                                .aria_label(message)
                                .absolute()
                                .size_full(),
                        )
                    }),
            )
            .when_some(failure, |tr, message| {
                tr.tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx))
            })
    }
}
