//! The file formats a table can be exported to, and imported from.

use std::path::Path;

use df_driver_api::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    /// An array of objects, one per row.
    Json,
    /// A table, to read in a document. Export only.
    Markdown,
    /// One SQL `insert` per row, written as the engine reads them. Export only.
    Insert(Engine),
    /// One SQL `update` per row, which finds it by its primary key. Export only.
    Update(Engine),
    /// The condition of each row, joined with `or`. Export only.
    Where(Engine),
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Markdown => "md",
            Self::Insert(_) | Self::Update(_) | Self::Where(_) => "sql",
        }
    }

    /// The importable format a file's extension names, case ignored.
    pub fn of_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        [Self::Csv, Self::Tsv, Self::Json]
            .into_iter()
            .find(|format| format.extension() == extension)
    }
}
