//! Delimited text as the user names and describes it: what is between the fields, what is
//! around them, and how NULL is written.

use serde::{Deserialize, Serialize};

/// A named way to write and read delimited text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvFormat {
    pub name: String,
    pub separator: char,
    pub quote: char,
    /// The first line holds the column names.
    pub header: bool,
    /// What an unquoted field holds to be NULL. The same text as a value is quoted.
    pub null_text: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CsvFormatError {
    #[error("Name required")]
    NoName,
    #[error("There is already a format called {0}")]
    NameTaken(String),
    #[error("The separator and the quote must differ")]
    SameCharacter,
    #[error("A line break can't be the separator or the quote")]
    LineBreak,
    #[error("The NULL text can't hold the separator, the quote or a line break")]
    NullText,
}

/// The names of the formats that are always offered.
const BUILT_IN: [&str; 2] = ["CSV", "TSV"];

impl CsvFormat {
    /// RFC 4180: NULL is an empty field and the empty string is `""`.
    pub(crate) fn csv(header: bool) -> Self {
        Self::plain(BUILT_IN[0], ',', header)
    }

    pub(crate) fn tsv(header: bool) -> Self {
        Self::plain(BUILT_IN[1], '\t', header)
    }

    fn plain(name: &str, separator: char, header: bool) -> Self {
        Self {
            name: name.to_owned(),
            separator,
            quote: '"',
            header,
            null_text: String::new(),
        }
    }

    /// Whether what is written this way can be read back.
    pub fn check(&self) -> Result<(), CsvFormatError> {
        let line_break = |c: char| matches!(c, '\n' | '\r');
        if self.name.trim().is_empty() {
            Err(CsvFormatError::NoName)
        } else if line_break(self.separator) || line_break(self.quote) {
            Err(CsvFormatError::LineBreak)
        } else if self.separator == self.quote {
            Err(CsvFormatError::SameCharacter)
        } else if self
            .null_text
            .contains(|c| line_break(c) || c == self.separator || c == self.quote)
        {
            Err(CsvFormatError::NullText)
        } else {
            Ok(())
        }
    }
}

/// The formats a new user finds beside CSV and TSV.
pub(crate) fn defaults() -> Vec<CsvFormat> {
    vec![
        CsvFormat::plain("Semicolon-separated", ';', true),
        CsvFormat::plain("Pipe-separated", '|', true),
    ]
}

/// Whether each format can be read back and has a name of its own, ignoring case.
pub(crate) fn check(formats: &[CsvFormat]) -> Result<(), CsvFormatError> {
    let mut taken = BUILT_IN.map(str::to_lowercase).to_vec();
    for format in formats {
        format.check()?;
        let name = format.name.trim().to_lowercase();
        if taken.contains(&name) {
            return Err(CsvFormatError::NameTaken(format.name.clone()));
        }
        taken.push(name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> CsvFormat {
        CsvFormat::plain(name, ';', true)
    }

    #[test]
    fn a_format_that_could_not_be_read_back_is_refused() {
        let format = named("Mine");
        assert_eq!(format.check(), Ok(()));
        for (changed, error) in [
            (named(" "), CsvFormatError::NoName),
            (
                CsvFormat {
                    quote: ';',
                    ..format.clone()
                },
                CsvFormatError::SameCharacter,
            ),
            (
                CsvFormat {
                    separator: '\n',
                    ..format.clone()
                },
                CsvFormatError::LineBreak,
            ),
            (
                CsvFormat {
                    null_text: "a;b".into(),
                    ..format.clone()
                },
                CsvFormatError::NullText,
            ),
        ] {
            assert_eq!(changed.check(), Err(error));
        }
    }

    #[test]
    fn names_are_unique_and_leave_the_built_in_ones() {
        assert_eq!(check(&defaults()), Ok(()));
        for formats in [vec![named("csv")], vec![named("Mine"), named("MINE")]] {
            let last = formats.last().map(|format| format.name.clone());
            let taken = last.map(CsvFormatError::NameTaken);
            assert_eq!(check(&formats).err(), taken);
        }
    }
}
