//! Delimited text, CSV and TSV as PostgreSQL's `COPY ... CSV` writes them: a field is
//! quoted only when it is empty, reads as NULL would, or holds the separator, a quote or
//! a line break. So NULL (an unquoted field) and the same text as a value stay distinct.

use df_driver_api::{Column, Row};

use crate::CsvFormat;

pub(super) fn header(out: &mut Vec<u8>, format: &CsvFormat, columns: &[Column]) {
    let names = columns.iter().map(|c| Some(c.name.as_str()));
    record(out, format, names);
}

pub(super) fn rows(out: &mut Vec<u8>, format: &CsvFormat, rows: &[Row]) {
    for row in rows {
        record(out, format, row.iter().map(Option::as_deref));
    }
}

fn record<'a>(
    out: &mut Vec<u8>,
    format: &CsvFormat,
    fields: impl Iterator<Item = Option<&'a str>>,
) {
    for (ix, value) in fields.enumerate() {
        if ix > 0 {
            push(out, format.separator);
        }
        field(out, format, value);
    }
    out.push(b'\n');
}

fn field(out: &mut Vec<u8>, format: &CsvFormat, value: Option<&str>) {
    let Some(text) = value else {
        out.extend_from_slice(format.null_text.as_bytes());
        return;
    };
    let quote = format.quote;
    let needs_quotes = text.is_empty()
        || text == format.null_text
        // Bare at the start of a file, it would be read as a byte order mark.
        || text.starts_with('\u{feff}')
        || text.contains([format.separator, quote, '\n', '\r']);
    if !needs_quotes {
        out.extend_from_slice(text.as_bytes());
        return;
    }
    push(out, quote);
    for (ix, part) in text.split(quote).enumerate() {
        if ix > 0 {
            push(out, quote);
            push(out, quote);
        }
        out.extend_from_slice(part.as_bytes());
    }
    push(out, quote);
}

fn push(out: &mut Vec<u8>, c: char) {
    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(format: CsvFormat, row: &[Option<&str>]) -> String {
        let mut out = Vec::new();
        rows(
            &mut out,
            &format,
            &[row.iter().map(|v| v.map(str::to_owned)).collect()],
        );
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn null_and_empty_string_differ() {
        assert_eq!(line(CsvFormat::csv(false), &[None, Some("")]), ",\"\"\n");
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(
            line(CsvFormat::csv(false), &[Some("plain"), Some("ñandú 😀")]),
            "plain,ñandú 😀\n"
        );
        assert_eq!(line(CsvFormat::csv(false), &[Some("a,b")]), "\"a,b\"\n");
        assert_eq!(
            line(CsvFormat::csv(false), &[Some("\u{feff}x")]),
            "\"\u{feff}x\"\n"
        );
        assert_eq!(
            line(CsvFormat::csv(false), &[Some("say \"hi\"")]),
            "\"say \"\"hi\"\"\"\n"
        );
        assert_eq!(
            line(CsvFormat::csv(false), &[Some("one\ntwo")]),
            "\"one\ntwo\"\n"
        );
    }

    #[test]
    fn the_separator_decides_what_is_quoted() {
        assert_eq!(
            line(CsvFormat::tsv(false), &[Some("a,b"), Some("c\td")]),
            "a,b\t\"c\td\"\n"
        );
    }
}
