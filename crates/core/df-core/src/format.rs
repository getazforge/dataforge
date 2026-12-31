//! The file formats a table can be exported to, and imported from.

use std::path::Path;

use df_driver_api::Engine;

use crate::csv_format::CsvFormat;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    /// Delimited text as the user described it.
    Delimited(CsvFormat),
    /// A workbook of one sheet, whose columns have the engine's types. Export only.
    Xlsx(Engine),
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
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Csv | Self::Delimited(_) => "csv",
            Self::Tsv => "tsv",
            Self::Xlsx(_) => "xlsx",
            Self::Json => "json",
            Self::Markdown => "md",
            Self::Insert(_) | Self::Update(_) | Self::Where(_) => "sql",
        }
    }

    /// How the fields of a delimited format are written, `None` for the other formats.
    /// `header` is for CSV and TSV: a described format has its own.
    pub fn delimited(&self, header: bool) -> Option<CsvFormat> {
        match self {
            Self::Csv => Some(CsvFormat::csv(header)),
            Self::Tsv => Some(CsvFormat::tsv(header)),
            Self::Delimited(format) => Some(format.clone()),
            _ => None,
        }
    }

    /// The format a text of this one has: a workbook's cells are copied as TSV.
    pub(crate) fn in_text(self) -> Self {
        match self {
            Self::Xlsx(_) => Self::Tsv,
            format => format,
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
