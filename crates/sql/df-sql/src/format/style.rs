//! What the user chooses of the formatter's layout.

/// How keywords are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeywordCase {
    #[default]
    Lower,
    Upper,
    AsWritten,
}

/// Where the lines of a `select` list break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColumnBreaks {
    /// Nowhere: the list stays on one line.
    #[default]
    Never,
    AfterComma,
    BeforeComma,
}

/// The layout [`reformat`](super::reformat) writes. Each major clause starts a line in
/// all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub keyword_case: KeywordCase,
    pub column_breaks: ColumnBreaks,
    /// Every `and` and `or` of a condition starts a line.
    pub break_conditions: bool,
    /// The lines of a subquery are indented under the query around it.
    pub indent_subqueries: bool,
    /// Spaces per level.
    pub indent: usize,
    /// A level is one tab, whatever `indent` says.
    pub indent_with_tabs: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            keyword_case: KeywordCase::default(),
            column_breaks: ColumnBreaks::default(),
            break_conditions: false,
            indent_subqueries: false,
            indent: 4,
            indent_with_tabs: false,
        }
    }
}
