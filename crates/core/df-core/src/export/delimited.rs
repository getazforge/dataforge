//! Delimited text as PostgreSQL's `COPY ... CSV` writes it (RFC 4180 for commas): a
//! field is quoted only when it holds the separator, a quote or a line break, so NULL
//! (an empty field) and the empty string (`""`) stay distinct.

use df_driver_api::{Column, Row};

pub(super) fn header(out: &mut Vec<u8>, separator: u8, columns: &[Column]) {
    record(
        out,
        separator,
        columns.iter().map(|c| Some(c.name.as_str())),
    );
}

pub(super) fn rows(out: &mut Vec<u8>, separator: u8, rows: &[Row]) {
    for row in rows {
        record(out, separator, row.iter().map(Option::as_deref));
    }
}

fn record<'a>(out: &mut Vec<u8>, separator: u8, fields: impl Iterator<Item = Option<&'a str>>) {
    for (ix, value) in fields.enumerate() {
        if ix > 0 {
            out.push(separator);
        }
        field(out, separator, value);
    }
    out.push(b'\n');
}

fn field(out: &mut Vec<u8>, separator: u8, value: Option<&str>) {
    let Some(text) = value else {
        return;
    };
    let needs_quotes = text.is_empty()
        || text
            .bytes()
            .any(|b| b == separator || matches!(b, b'"' | b'\n' | b'\r'));
    if !needs_quotes {
        out.extend_from_slice(text.as_bytes());
        return;
    }
    out.push(b'"');
    out.extend_from_slice(text.replace('"', "\"\"").as_bytes());
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(separator: u8, row: &[Option<&str>]) -> String {
        let mut out = Vec::new();
        rows(
            &mut out,
            separator,
            &[row.iter().map(|v| v.map(str::to_owned)).collect()],
        );
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn null_and_empty_string_differ() {
        assert_eq!(line(b',', &[None, Some("")]), ",\"\"\n");
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(
            line(b',', &[Some("plain"), Some("ñandú 😀")]),
            "plain,ñandú 😀\n"
        );
        assert_eq!(line(b',', &[Some("a,b")]), "\"a,b\"\n");
        assert_eq!(line(b',', &[Some("say \"hi\"")]), "\"say \"\"hi\"\"\"\n");
        assert_eq!(line(b',', &[Some("one\ntwo")]), "\"one\ntwo\"\n");
    }

    #[test]
    fn the_separator_decides_what_is_quoted() {
        assert_eq!(line(b'\t', &[Some("a,b"), Some("c\td")]), "a,b\t\"c\td\"\n");
    }
}
