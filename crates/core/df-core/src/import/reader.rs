//! Reads the records of a file to import. Delimited files are read a record at a time;
//! a JSON file is parsed whole.
//!
//! Delimited text follows what export writes: an unquoted field that holds the format's
//! NULL text is NULL. For CSV and TSV that is an empty field, and `""` is the empty string.
//! Blank lines are skipped, except in a file of one column: there one is a NULL.

use std::collections::VecDeque;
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
        lines: BufReader<File>,
        format: CsvFormat,
        lines_read: u64,
        /// A blank line is a record whose only field is NULL.
        blank_is_null: bool,
    },
    Json(VecDeque<Record>),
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
            let (names, records) = json_records(&tokio::fs::read(path).await?)?;
            return Ok((Self::Json(records.into()), Some(names)));
        }
        let unsupported = || CoreError::UnsupportedImportFormat(format.extension());
        let format = format.delimited(header).ok_or_else(unsupported)?;
        let header = format.header;
        let mut reader = Self::Delimited {
            lines: BufReader::new(File::open(path).await?),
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
            Self::Json(records) => Ok(records.pop_front()),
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
                return Err(CoreError::MalformedFile {
                    line: start,
                    reason: "a quoted field is never closed".into(),
                });
            }
            *lines_read += 1;
            quotes += text[checked..].matches(format.quote).count();
            if quotes % 2 == 0 {
                break;
            }
        }
        let record = text.strip_suffix('\n').unwrap_or(&text);
        let record = record.strip_suffix('\r').unwrap_or(record);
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

/// The keys of the first object and one record per object, values in key order.
/// Numbers keep their digits; nested arrays and objects become their JSON text.
fn json_records(bytes: &[u8]) -> Result<(Vec<String>, Vec<Record>), CoreError> {
    let objects: Vec<serde_json::Map<String, serde_json::Value>> = serde_json::from_slice(bytes)
        .map_err(|err| CoreError::MalformedFile {
            line: err.line() as u64,
            reason: err.to_string(),
        })?;
    let names: Vec<String> = objects
        .first()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    let records = objects
        .iter()
        .zip(1..)
        .map(|(object, line)| Record {
            line,
            fields: names
                .iter()
                .map(|name| json_text(object.get(name)))
                .collect(),
        })
        .collect();
    Ok((names, records))
}

fn json_text(value: Option<&serde_json::Value>) -> Option<String> {
    match value? {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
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

    #[test]
    fn json_keeps_key_order_digits_and_null() {
        let (names, records) =
            json_records(br#"[{"id": 1, "n": 12345678901234567890.5, "t": null, "b": true}]"#)
                .unwrap();
        assert_eq!(names, ["id", "n", "t", "b"]);
        assert_eq!(
            records[0].fields,
            owned(&[
                Some("1"),
                Some("12345678901234567890.5"),
                None,
                Some("true")
            ])
        );
    }
}
