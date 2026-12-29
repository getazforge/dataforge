//! What copying a whole column takes, from the copy chord and the header's menu. Part of a
//! column is never copied.

use df_core::grid::Value;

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
