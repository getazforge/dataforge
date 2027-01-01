//! Reads the records of a file to import, one at a time.
//!
//! Delimited text follows what export writes: an unquoted field that holds the format's
//! NULL text is NULL. For CSV and TSV that is an empty field, and `""` is the empty string.
//! Blank lines are skipped, except in a file of one column: there one is a NULL.

mod json;

use std::io::ErrorKind;
use std::path::Path;

use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::{CoreError, CsvFormat, Format};

/// One record and where it starts: the line for delimited text, the object's position
/// (from 1) for JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub line: u64,
    pub fields: Vec<Option<String>>,
}

#[derive(Debug)]
pub(super) enum Reader {
    Delimited {
        lines: Box<BufReader<File>>,
        format: CsvFormat,
        lines_read: u64,
        /// A blank line is a record whose only field is NULL.
        blank_is_null: bool,
    },
    Json(json::Records),
}

impl Reader {
    /// Opens `path` and returns the reader with the column names: the first record when
    /// `header` is set (delimited), the keys of the first object (JSON), else `None`.
    pub async fn open(
        path: &Path,
        format: &Format,
        header: bool,
    ) -> Result<(Self, Option<Vec<String>>), CoreError> {
        if matches!(format, Format::Json) {
            let (records, names) = json::open(path).await?;
            return Ok((Self::Json(records), Some(names)));
        }
        let unsupported = || CoreError::UnsupportedImportFormat(format.extension());
        let format = format.delimited(header).ok_or_else(unsupported)?;
        let header = format.header;
        let mut reader = Self::Delimited {
            lines: Box::new(BufReader::new(File::open(path).await?)),
            format,
            lines_read: 0,
            blank_is_null: false,
        };
        let names = match header {
            true => reader.next().await?.map(|record| {
                record
                    .fields
                    .into_iter()
                    .map(Option::unwrap_or_default)
                    .collect()
            }),
            false => None,
        };
        Ok((reader, names))
    }

    pub async fn next(&mut self) -> Result<Option<Record>, CoreError> {
        match self {
            Self::Json(records) => records.next().await,
            Self::Delimited {
                lines,
                format,
                lines_read,
                blank_is_null,
            } => {
                let first = *lines_read == 0;
                let record = next_delimited(lines, format, lines_read, *blank_is_null).await?;
                if first {
                    let one_column = record.as_ref().is_some_and(|r| r.fields.len() == 1);
                    *blank_is_null = one_column && format.null_text.is_empty();
                }
                Ok(record)
            }
        }
    }
}

/// The records of delimited `text` held in memory, one at a time, read as a file's are, but
/// that a blank line is kept: it is a record of one empty field.
pub fn records<'a>(
    text: &'a str,
    format: &'a CsvFormat,
) -> impl Iterator<Item = Result<Vec<Option<String>>, CoreError>> + 'a {
    let mut lines = text.split_inclusive('\n');
    let (mut start, mut line) = (0, 0);
    std::iter::from_fn(move || {
        let first = line + 1;
        let (mut length, mut quotes) = (0, 0);
        for part in lines.by_ref() {
            line += 1;
            length += part.len();
            quotes += part.matches(format.quote).count();
            if quotes % 2 == 0 {
                let record = &text[start..start + length];
                start += length;
                return Some(Ok(fields(without_end(record), format)));
            }
        }
        (length > 0).then(|| {
            start += length;
            Err(unclosed(first))
        })
    })
}

fn without_end(record: &str) -> &str {
    let record = record.strip_suffix('\n').unwrap_or(record);
    record.strip_suffix('\r').unwrap_or(record)
}

fn unclosed(line: u64) -> CoreError {
    CoreError::MalformedFile {
        line,
        reason: "a quoted field is never closed".into(),
    }
}

/// Reads lines until the quotes balance, as a quoted field may hold line breaks.
async fn next_delimited(
    lines: &mut BufReader<File>,
    format: &CsvFormat,
    lines_read: &mut u64,
    blank_is_null: bool,
) -> Result<Option<Record>, CoreError> {
    let mut text = String::new();
    loop {
        let start = *lines_read + 1;
        text.clear();
        let mut quotes = 0;
        loop {
            let checked = text.len();
            let read = lines.read_line(&mut text).await;
            let read = read.map_err(|err| match err.kind() {
                ErrorKind::InvalidData => CoreError::MalformedFile {
                    line: *lines_read + 1,
                    reason: "the text is not UTF-8".into(),
                },
                _ => err.into(),
            })?;
            if read == 0 {
                if text.is_empty() {
                    return Ok(None);
                }
                return Err(unclosed(start));
            }
            *lines_read += 1;
            quotes += text[checked..].matches(format.quote).count();
            if quotes % 2 == 0 {
                break;
            }
        }
        let record = without_end(&text);
        if !record.is_empty() || blank_is_null {
            return Ok(Some(Record {
                line: start,
                fields: fields(record, format),
            }));
        }
    }
}

fn fields(record: &str, format: &CsvFormat) -> Vec<Option<String>> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut in_quotes = false;
    let mut chars = record.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c == format.quote && in_quotes && chars.peek() == Some(&c) => {
                current.push(c);
                chars.next();
            }
            c if c == format.quote => {
                in_quotes = !in_quotes;
                quoted = true;
            }
            c if c == format.separator && !in_quotes => {
                fields.push(field(&mut current, quoted, format));
                quoted = false;
            }
            c => current.push(c),
        }
    }
    fields.push(field(&mut current, quoted, format));
    fields
}

fn field(current: &mut String, quoted: bool, format: &CsvFormat) -> Option<String> {
    let text = std::mem::take(current);
    (quoted || text != format.null_text).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(values: &[Option<&str>]) -> Vec<Option<String>> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    #[test]
    fn null_empty_and_quoted_separators() {
        assert_eq!(
            fields("1,,\"\",\"a, \"\"b\"\"\"", &CsvFormat::csv(false)),
            owned(&[Some("1"), None, Some(""), Some("a, \"b\"")])
        );
        assert_eq!(
            fields("a,b\tc", &CsvFormat::tsv(false)),
            owned(&[Some("a,b"), Some("c")])
        );
    }

    #[test]
    fn records_in_memory_keep_blank_lines_and_quoted_line_breaks() {
        let format = CsvFormat::tsv(false);
        let read: Result<Vec<_>, _> = records("a\t\"b\nc\"\r\n\nd", &format).collect();
        assert_eq!(
            read.unwrap(),
            [
                owned(&[Some("a"), Some("b\nc")]),
                owned(&[None]),
                owned(&[Some("d")])
            ]
        );
        assert!(records("\"open\n", &format).any(|record| record.is_err()));
    }

    #[test]
    fn a_described_format_reads_its_own_null_and_quotes() {
        let format = CsvFormat {
            separator: '|',
            quote: '\'',
            null_text: "NULL".into(),
            ..CsvFormat::csv(false)
        };
        assert_eq!(
            fields("NULL||'NULL'|'it''s'|'a|b'|\"c\"", &format),
            owned(&[
                None,
                Some(""),
                Some("NULL"),
                Some("it's"),
                Some("a|b"),
                Some("\"c\"")
            ])
        );
    }
}
