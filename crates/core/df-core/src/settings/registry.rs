//! What the settings page shows of each setting, and which values each one takes.

use serde_json::Value;

/// The results toolbar of each console, as a place to change a setting.
pub const RESULTS_TOOLBAR: &str = "results toolbar";

pub const APPEARANCE: &str = "Appearance";
pub const EDITOR: &str = "Editor";
pub const CODE_STYLE: &str = "Code style";
pub const DATA_GRID: &str = "Data grid";
pub const CSV_FORMATS: &str = "CSV formats";
pub const QUERY_EXECUTION: &str = "Query execution";
pub const SHORTCUTS: &str = "Shortcuts";

/// What the settings page shows of one setting. Its default is that of
/// [`Settings::default`](super::Settings::default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in the settings file.
    pub key: &'static str,
    pub label: &'static str,
    pub page: &'static str,
    /// The title over it and its neighbours; empty on a page with a single subject.
    pub group: &'static str,
    pub kind: Kind,
    /// Where else than its settings page it can be changed.
    pub also_in: &'static [&'static str],
}

/// The values a setting takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Toggle,
    /// One of these: its name in the file and its label.
    Choice(&'static [(&'static str, &'static str)]),
    /// A whole number between the two, both included.
    Number(u32, u32),
    Text,
    /// The name of an installed font; empty for the default one.
    Font,
    /// The list of named delimited formats.
    CsvFormats,
    /// The keys of actions, as changes to the scheme.
    Shortcuts,
}

impl Kind {
    /// Whether a setting of this kind can hold `value`, as far as the kind tells.
    pub(super) fn takes(self, value: &Value) -> bool {
        match self {
            Self::Toggle => value.is_boolean(),
            Self::Choice(choices) => choices.iter().any(|(name, _)| value == *name),
            Self::Number(min, max) => value
                .as_u64()
                .is_some_and(|number| (u64::from(min)..=u64::from(max)).contains(&number)),
            Self::Text | Self::Font => value.is_string(),
            Self::CsvFormats => value.is_array(),
            Self::Shortcuts => value.is_object(),
        }
    }
}

const fn setting(
    page: &'static str,
    group: &'static str,
    key: &'static str,
    label: &'static str,
    kind: Kind,
) -> Setting {
    Setting {
        key,
        label,
        page,
        group,
        kind,
        also_in: &[],
    }
}

const FONT_SIZE: Kind = Kind::Number(8, 32);

static SETTINGS: [Setting; 29] = [
    setting(
        APPEARANCE,
        "Window",
        "theme",
        "Theme",
        Kind::Choice(&[("system", "System"), ("dark", "Dark"), ("light", "Light")]),
    ),
    setting(
        APPEARANCE,
        "Window",
        "density",
        "Density",
        Kind::Choice(&[("comfortable", "Comfortable"), ("compact", "Compact")]),
    ),
    setting(APPEARANCE, "Font", "ui_font", "Interface font", Kind::Font),
    setting(
        APPEARANCE,
        "Font",
        "ui_font_size",
        "Interface font size",
        Kind::Number(10, 24),
    ),
    setting(EDITOR, "", "editor_font", "Editor font", Kind::Font),
    setting(
        EDITOR,
        "",
        "editor_font_size",
        "Editor font size",
        FONT_SIZE,
    ),
    setting(EDITOR, "", "soft_wrap", "Soft wrap", Kind::Toggle),
    setting(EDITOR, "", "line_numbers", "Line numbers", Kind::Toggle),
    setting(
        EDITOR,
        "",
        "indent_with_tabs",
        "Indent with tabs",
        Kind::Toggle,
    ),
    setting(
        EDITOR,
        "",
        "complete_while_typing",
        "Complete while typing",
        Kind::Toggle,
    ),
    setting(
        EDITOR,
        "",
        "close_pairs",
        "Close brackets and quotes",
        Kind::Toggle,
    ),
    setting(
        EDITOR,
        "",
        "highlight_statement",
        "Highlight current statement",
        Kind::Toggle,
    ),
    setting(
        CODE_STYLE,
        "Case",
        "keyword_case",
        "Keywords",
        Kind::Choice(&[
            ("lower", "select"),
            ("upper", "SELECT"),
            ("as_written", "As written"),
        ]),
    ),
    setting(
        CODE_STYLE,
        "Line breaks",
        "column_breaks",
        "Columns",
        Kind::Choice(&[
            ("never", "On one line"),
            ("after_comma", "One per line"),
            ("before_comma", "Commas first"),
        ]),
    ),
    setting(
        CODE_STYLE,
        "Line breaks",
        "break_conditions",
        "One condition per line",
        Kind::Toggle,
    ),
    setting(
        CODE_STYLE,
        "Indentation",
        "indent_subqueries",
        "Indent subqueries",
        Kind::Toggle,
    ),
    setting(
        CODE_STYLE,
        "Indentation",
        "indent_size",
        "Indent",
        Kind::Number(1, 8),
    ),
    setting(
        DATA_GRID,
        "Limits",
        "page_size",
        "Page size",
        Kind::Number(1, 10_000),
    ),
    setting(
        DATA_GRID,
        "Limits",
        "max_cell_bytes",
        "Max bytes per cell",
        Kind::Number(16, 1_048_576),
    ),
    setting(DATA_GRID, "Values", "null_text", "NULL text", Kind::Text),
    setting(
        DATA_GRID,
        "Values",
        "date_format",
        "Date format",
        Kind::Choice(&[
            ("iso", "2026-12-31"),
            ("day_first", "31/12/2026"),
            ("month_first", "12/31/2026"),
        ]),
    ),
    setting(
        DATA_GRID,
        "Values",
        "number_format",
        "Number format",
        Kind::Choice(&[
            ("plain", "1234.5"),
            ("comma", "1,234.5"),
            ("point", "1.234,5"),
        ]),
    ),
    setting(DATA_GRID, "Rows", "grid_font", "Grid font", Kind::Font),
    setting(
        DATA_GRID,
        "Rows",
        "grid_font_size",
        "Grid font size",
        FONT_SIZE,
    ),
    setting(
        DATA_GRID,
        "Rows",
        "zebra_rows",
        "Alternate row colors",
        Kind::Toggle,
    ),
    setting(CSV_FORMATS, "", "csv_formats", "Formats", Kind::CsvFormats),
    Setting {
        also_in: &[RESULTS_TOOLBAR],
        ..setting(
            QUERY_EXECUTION,
            "",
            "open_results_in_new_tab",
            "Open results in new tabs",
            Kind::Toggle,
        )
    },
    setting(
        SHORTCUTS,
        "",
        "keymap_scheme",
        "Scheme",
        Kind::Choice(&[("default", "Default"), ("desktop", "Desktop")]),
    ),
    setting(SHORTCUTS, "", "shortcuts", "Keys", Kind::Shortcuts),
];

/// Every setting, in the order the pages show them.
pub fn settings() -> &'static [Setting] {
    &SETTINGS
}
