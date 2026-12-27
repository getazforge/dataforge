//! Writes rows held in memory as a Markdown table.

use df_driver_api::{Column, Row};

/// A header line, the separator and one line per row. NULL is an empty cell, so it
/// reads like the empty string: Markdown has no way to tell them apart.
pub fn to_markdown(columns: &[Column], batch: &[Row]) -> String {
    let mut out = String::new();
    header(&mut out, columns);
    rows(&mut out, batch);
    out
}

/// The header line and the separator.
pub(super) fn header(out: &mut String, columns: &[Column]) {
    line(out, columns.iter().map(|column| cell(&column.name)));
    line(out, columns.iter().map(|_| "---".to_owned()));
}

pub(super) fn rows(out: &mut String, batch: &[Row]) {
    for row in batch {
        let values = row.iter().map(|value| value.as_deref().unwrap_or_default());
        line(out, values.map(cell));
    }
}

fn line(out: &mut String, cells: impl Iterator<Item = String>) {
    out.push('|');
    for cell in cells {
        out.push_str(&format!(" {cell} |"));
    }
    out.push('\n');
}

/// `text` without what would end its cell or its line.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace(['\r', '\n'], "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(names: &[&str]) -> Vec<Column> {
        names
            .iter()
            .map(|name| Column {
                name: (*name).into(),
                type_name: "text".into(),
            })
            .collect()
    }

    #[test]
    fn writes_the_header_the_separator_and_each_row() {
        let rows = [
            vec![Some("1".into()), None],
            vec![Some("2".into()), Some(String::new())],
        ];
        assert_eq!(
            to_markdown(&columns(&["id", "note"]), &rows),
            "| id | note |\n| --- | --- |\n| 1 |  |\n| 2 |  |\n"
        );
    }

    #[test]
    fn keeps_each_value_in_its_cell_and_line() {
        let values = [
            "a|b",
            "say \"hi\" 'there'",
            r"C:\tmp",
            "one\ntwo\r\nthree\rfour",
            "ñandú 😀",
        ];
        let row = values.map(|value| Some(value.to_owned())).to_vec();
        assert_eq!(
            to_markdown(&columns(&["a|b", "q", "path", "lines", "text"]), &[row]),
            "| a\\|b | q | path | lines | text |\n\
             | --- | --- | --- | --- | --- |\n\
             | a\\|b | say \"hi\" 'there' | C:\\tmp | one<br>two<br>three<br>four | ñandú 😀 |\n"
        );
    }
}
