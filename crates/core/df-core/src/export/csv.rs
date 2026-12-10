//! RFC 4180 records: a field is quoted only when it holds a comma, a quote or a line
//! break, so NULL (an empty field) and the empty string (`""`) stay distinct.

use df_driver_api::{Column, Row};

pub(super) fn header(out: &mut Vec<u8>, columns: &[Column]) {
    record(out, columns.iter().map(|c| Some(c.name.as_str())));
}

pub(super) fn rows(out: &mut Vec<u8>, rows: &[Row]) {
    for row in rows {
        record(out, row.iter().map(Option::as_deref));
    }
}

fn record<'a>(out: &mut Vec<u8>, fields: impl Iterator<Item = Option<&'a str>>) {
    for (ix, value) in fields.enumerate() {
        if ix > 0 {
            out.push(b',');
        }
        field(out, value);
    }
    out.push(b'\n');
}

fn field(out: &mut Vec<u8>, value: Option<&str>) {
    let Some(text) = value else {
        return;
    };
    if !text.is_empty() && !text.contains([',', '"', '\n', '\r']) {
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

    fn csv(row: &[Option<&str>]) -> String {
        let mut out = Vec::new();
        rows(
            &mut out,
            &[row.iter().map(|v| v.map(str::to_owned)).collect()],
        );
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn null_and_empty_string_differ() {
        assert_eq!(csv(&[None, Some("")]), ",\"\"\n");
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(csv(&[Some("plain"), Some("ñandú 😀")]), "plain,ñandú 😀\n");
        assert_eq!(csv(&[Some("a,b")]), "\"a,b\"\n");
        assert_eq!(csv(&[Some("say \"hi\"")]), "\"say \"\"hi\"\"\"\n");
        assert_eq!(csv(&[Some("one\ntwo")]), "\"one\ntwo\"\n");
    }
}
