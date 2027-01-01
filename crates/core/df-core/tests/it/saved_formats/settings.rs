//! The settings the fixture was saved with: every one away from its default.

use std::collections::BTreeMap;

use df_core::csv_format::CsvFormat;
use df_core::keymap::Scheme;
use df_core::settings::{DateFormat, Density, NumberFormat, Settings, ThemeChoice};
use df_sql::format::{ColumnBreaks, KeywordCase};

pub(super) fn settings() -> Settings {
    Settings {
        theme: ThemeChoice::Light,
        ui_font: "Demo Sans".into(),
        ui_font_size: 16,
        density: Density::Compact,
        editor_font: "Demo Mono".into(),
        editor_font_size: 15,
        // The editor options came later than the fixtures, which do not name them.
        soft_wrap: true,
        line_numbers: true,
        indent_with_tabs: false,
        complete_while_typing: true,
        close_pairs: true,
        highlight_statement: false,
        keyword_case: KeywordCase::Upper,
        column_breaks: ColumnBreaks::BeforeComma,
        break_conditions: true,
        indent_subqueries: true,
        indent_size: 2,
        page_size: 500,
        max_cell_bytes: 2_048,
        null_text: "(null)".into(),
        date_format: DateFormat::DayFirst,
        number_format: NumberFormat::Point,
        grid_font: "Demo Grid".into(),
        grid_font_size: 12,
        zebra_rows: true,
        csv_formats: vec![CsvFormat {
            name: "Hash-separated".into(),
            separator: '#',
            quote: '\'',
            header: false,
            null_text: "\\N".into(),
        }],
        open_results_in_new_tab: true,
        // Later than the fixtures, which do not name them.
        keymap_scheme: Scheme::Default,
        shortcuts: BTreeMap::new(),
    }
}
