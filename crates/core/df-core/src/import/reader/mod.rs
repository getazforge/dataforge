//! Reads the records of a file to import, one at a time.
//!
//! Delimited text follows what export writes: an unquoted field that holds the format's
//! NULL text is NULL. For CSV and TSV that is an empty field, and `""` is the empty string.
//! A field is quoted only when its first character is a quote and its closing quote ends
//! it; any other quote is text, and stays.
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
        let (mut length, mut scan) = (0, Scan::default());
        for part in lines.by_ref() {
            line += 1;
            length += part.len();
            scan = scan.over(part, format);
            if scan != Scan::Quoted {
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

/// Reads lines until no quoted field is open, as one may hold line breaks.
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
        let mut scan = Scan::default();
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
            // A byte order mark would keep the first field from starting with its quote.
            if *lines_read == 1 && text.starts_with('\u{feff}') {
                text.remove(0);
            }
            scan = scan.over(&text[checked..], format);
            if scan != Scan::Quoted {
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

/// Where a scan of delimited text stands. A quote opens quoting only as the first character
/// of a field.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scan {
    #[default]
    FieldStart,
    Unquoted,
    Quoted,
    /// Past a quote inside quoting: it closed the field, unless it is doubled.
    Closed,
}

impl Scan {
    fn after(self, c: char, format: &CsvFormat) -> Self {
        match self {
            Self::FieldStart | Self::Closed if c == format.quote => Self::Quoted,
            Self::Quoted if c == format.quote => Self::Closed,
            Self::Quoted => Self::Quoted,
            _ if c == format.separator => Self::FieldStart,
            _ => Self::Unquoted,
        }
    }

    fn over(self, text: &str, format: &CsvFormat) -> Self {
        text.chars().fold(self, |scan, c| scan.after(c, format))
    }
}

fn fields(record: &str, format: &CsvFormat) -> Vec<Option<String>> {
    let mut fields = Vec::new();
    let (mut start, mut scan) = (0, Scan::default());
    for (at, c) in record.char_indices() {
        let next = scan.after(c, format);
        if next == Scan::FieldStart {
            fields.push(field(&record[start..at], scan, format));
            start = at + c.len_utf8();
        }
        scan = next;
    }
    fields.push(field(&record[start..], scan, format));
    fields
}

/// The value of the field written as `raw`, whose scan ended in `scan`. Only a quoted field
/// that ends with its closing quote loses its quotes: `"a"b` stays as it is written.
fn field(raw: &str, scan: Scan, format: &CsvFormat) -> Option<String> {
    if scan == Scan::Closed {
        let quote = format.quote.to_string();
        let inside = &raw[quote.len()..raw.len() - quote.len()];
        return Some(inside.replace(&quote.repeat(2), &quote));
    }
    (raw != format.null_text).then(|| raw.to_owned())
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
    fn a_quote_inside_a_field_is_text() {
        for (record, value) in [
            ("say \"hi\"", "say \"hi\""),
            ("5\" pipe", "5\" pipe"),
            ("\"say \"\"hi\"\"\"", "say \"hi\""),
            // Text after a closing quote: nothing is dropped.
            ("\"a\"b", "\"a\"b"),
            ("\"a\"b\"", "\"a\"b\""),
            ("\"a,b\" c", "\"a,b\" c"),
        ] {
            let read = fields(&format!("{record},x"), &CsvFormat::csv(false));
            assert_eq!(read, owned(&[Some(value), Some("x")]), "{record}");
        }
        assert_eq!(
            fields("5\" pipe\t\"a\tb\"\tsay \"hi\"", &CsvFormat::tsv(false)),
            owned(&[Some("5\" pipe"), Some("a\tb"), Some("say \"hi\"")])
        );
    }

    #[test]
    fn only_a_quoted_field_holds_a_line_break() {
        let format = CsvFormat::csv(false);
        let text = "5\" pipe\n\"one \"\"\ntwo\",say \"hi\"\r\nlast";
        let read: Result<Vec<_>, _> = records(text, &format).collect();
        assert_eq!(
            read.unwrap(),
            [
                owned(&[Some("5\" pipe")]),
                owned(&[Some("one \"\ntwo"), Some("say \"hi\"")]),
                owned(&[Some("last")])
            ]
        );
    }

    #[tokio::test]
    async fn a_file_is_split_by_the_same_quotes() {
        let name = format!("df-reader-quotes-{}.csv", std::process::id());
        let path = std::env::temp_dir().join(name);
        let text = "\u{feff}\"name\",size\nsay \"hi\",5\" pipe\n\"one\ntwo\",x\n";
        std::fs::write(&path, text).unwrap();
        let (mut reader, names) = Reader::open(&path, &Format::Csv, true).await.unwrap();
        // The reader holds the file open.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(names.unwrap(), ["name", "size"]);
        for (line, values) in [(2, ["say \"hi\"", "5\" pipe"]), (3, ["one\ntwo", "x"])] {
            let record = reader.next().await.unwrap().unwrap();
            assert_eq!(record.line, line);
            assert_eq!(record.fields, owned(&values.map(Some)));
        }
        assert_eq!(reader.next().await.unwrap(), None);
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
