//! The rows an import skipped: which ones, and why the server refused each.

use df_core::Format;
use df_core::export::{ExportOptions, to_text};
use df_core::import::{ImportReport, Rejection};
use df_driver_api::{Column as Named, RowSet};
use gpui_kit::assets::IconName;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{Moved, digits, one_line};
use crate::form_layout::line;
use crate::icons::icon_button;

/// More than a cell has room for.
const CELL_CHARACTERS: usize = 500;
const COLUMNS: [(&str, Pixels); 4] = [
    ("Line", px(80.)),
    ("Column", px(160.)),
    ("Value", px(240.)),
    ("Reason", px(640.)),
];

pub struct RefusedRows {
    title: SharedString,
    summary: SharedString,
    table: Entity<TableState<Refused>>,
}

/// A row for each rejection, with the [`COLUMNS`].
struct Refused(RowSet);

impl RefusedRows {
    pub fn new(
        file: &str,
        report: &ImportReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut summary = Moved::from(report).to_string();
        let listed = report.rejected.len() as u64;
        if listed < report.total_rejected {
            summary = format!("{summary} · first {} shown", digits(listed));
        }
        let refused = Refused::new(&report.rejected);
        Self {
            title: format!("Refused rows: {file}").into(),
            summary: summary.into(),
            table: cx.new(|cx| TableState::new(refused, window, cx)),
        }
    }

    pub fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn copy(&self, cx: &mut App) {
        let RowSet { columns, rows, .. } = &self.table.read(cx).delegate().0;
        let options = ExportOptions {
            format: Format::Tsv,
            header: true,
        };
        let text = to_text(columns, rows, options);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

impl Render for RefusedRows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let copy = icon_button("refused-copy", IconName::Copy, "Copy list")
            .xsmall()
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .text_sm()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(line("refused-summary", self.summary.clone()))
                    .child(copy),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).small()),
            )
    }
}

impl Refused {
    fn new(rejected: &[Rejection]) -> Self {
        let columns = COLUMNS.map(|(name, _)| Named {
            name: name.to_owned(),
            type_name: "text".to_owned(),
        });
        let rows = rejected.iter().map(|rejection| {
            vec![
                Some(rejection.line.to_string()),
                rejection.column.clone(),
                rejection.value.clone(),
                Some(rejection.reason()),
            ]
        });
        Self(RowSet {
            columns: columns.into(),
            rows: rows.collect(),
            has_more: false,
        })
    }
}

impl TableDelegate for Refused {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.0.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (name, width) = COLUMNS[col_ix];
        Column::new(name, name).width(width).movable(false)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let text = self.cell_text(row_ix, col_ix, cx);
        let text = one_line(&text, CELL_CHARACTERS);
        div().size_full().truncate().child(text)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let row = self.0.rows.get(row_ix);
        let value = row.and_then(|row| row.get(col_ix)?.clone());
        value.unwrap_or_default()
    }
}
