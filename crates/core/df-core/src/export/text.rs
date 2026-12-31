//! Writes rows already held in memory to a string, byte for byte as [`super::to_file`]
//! writes them to a file (the clipboard, for one).

use df_driver_api::{Column, Row};

use super::{ExportOptions, begin, end, rows};

/// UPDATE statements need the rows' table, which this is not told: it writes none,
/// and [`super::to_update`] does. The text of a workbook is TSV.
pub fn to_text(columns: &[Column], batch: &[Row], mut options: ExportOptions) -> String {
    options.format = options.format.in_text();
    let mut out = Vec::new();
    begin(&mut out, &options, columns);
    // Only UPDATE statements can fail, for want of a table, and then write nothing.
    let _ = rows(&mut out, &options.format, None, columns, batch, true);
    end(&mut out, &options.format, !batch.is_empty());
    // Nothing is lost: the writers only copy `str` contents and add ASCII.
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use async_trait::async_trait;
    use df_driver_api::{DriverError, Engine, RowStream};

    use super::super::write;
    use super::*;
    use crate::{CsvFormat, Format};

    struct Held {
        columns: Vec<Column>,
        rows: Vec<Row>,
    }

    #[async_trait]
    impl RowStream for Held {
        fn columns(&self) -> &[Column] {
            &self.columns
        }

        async fn next_batch(&mut self, max_rows: usize) -> Result<Vec<Row>, DriverError> {
            let len = max_rows.min(self.rows.len());
            Ok(self.rows.drain(..len).collect())
        }
    }

    fn columns() -> Vec<Column> {
        [("id", "int4"), ("note", "text")]
            .map(|(name, type_name)| Column {
                name: name.into(),
                type_name: type_name.into(),
            })
            .into()
    }

    /// NULL, the empty string, both separators, quotes, a newline and non-ASCII text.
    fn sample() -> Vec<Row> {
        [
            None,
            Some(""),
            Some("a,b\tc"),
            Some("say \"hi\""),
            Some("one\ntwo"),
            Some("ñandú 😀"),
        ]
        .iter()
        .enumerate()
        .map(|(ix, note)| vec![Some(ix.to_string()), note.map(str::to_owned)])
        .collect()
    }

    fn text(format: Format, header: bool) -> String {
        to_text(&columns(), &sample(), ExportOptions { format, header })
    }

    #[test]
    fn csv_quotes_what_needs_it() {
        assert_eq!(
            text(Format::Csv, true),
            "id,note\n0,\n1,\"\"\n2,\"a,b\tc\"\n3,\"say \"\"hi\"\"\"\n4,\"one\ntwo\"\n5,ñandú 😀\n"
        );
    }

    fn custom() -> CsvFormat {
        CsvFormat {
            name: "Mine".into(),
            separator: ';',
            quote: '\'',
            header: true,
            null_text: "NULL".into(),
        }
    }

    #[test]
    fn a_described_format_has_its_own_header_and_null() {
        let rows = [
            None,
            Some(""),
            Some("NULL"),
            Some("a;b"),
            Some("it's"),
            Some("a,\"b\""),
        ]
        .map(|note| vec![Some("1".to_owned()), note.map(str::to_owned)]);
        let options = ExportOptions {
            format: Format::Delimited(custom()),
            header: false,
        };

        assert_eq!(
            to_text(&columns(), &rows, options),
            "id;note\n1;NULL\n1;''\n1;'NULL'\n1;'a;b'\n1;'it''s'\n1;a,\"b\"\n"
        );
    }

    #[test]
    fn tsv_without_the_header() {
        assert_eq!(
            text(Format::Tsv, false),
            "0\t\n1\t\"\"\n2\t\"a,b\tc\"\n3\t\"say \"\"hi\"\"\"\n4\t\"one\ntwo\"\n5\tñandú 😀\n"
        );
    }

    #[test]
    fn a_workbook_is_copied_as_tsv() {
        let workbook = text(Format::Xlsx(Engine::Postgres), true);
        assert_eq!(workbook, text(Format::Tsv, true));
    }

    #[test]
    fn json_keeps_null_and_escapes() {
        let values = ["null", r#""""#, r#""a,b\tc""#, r#""say \"hi\"""#];
        let values = values.into_iter().chain([r#""one\ntwo""#, "\"ñandú 😀\""]);
        let objects: Vec<String> = values
            .enumerate()
            .map(|(ix, note)| format!("  {{\n    \"id\": {ix},\n    \"note\": {note}\n  }}"))
            .collect();
        assert_eq!(
            text(Format::Json, true),
            format!("[\n{}\n]\n", objects.join(",\n"))
        );
    }

    #[tokio::test]
    async fn matches_the_file_export() {
        let formats = [
            Format::Csv,
            Format::Tsv,
            Format::Delimited(custom()),
            Format::Json,
            Format::Markdown,
            Format::Insert(Engine::Postgres),
            Format::Where(Engine::Postgres),
        ];
        for format in formats {
            for header in [true, false] {
                for rows in [sample(), Vec::new()] {
                    let options = ExportOptions {
                        format: format.clone(),
                        header,
                    };
                    let expected = to_text(&columns(), &rows, options.clone());
                    let mut stream = Held {
                        columns: columns(),
                        rows,
                    };
                    let cancel = AtomicBool::new(false);
                    let mut out = Vec::new();
                    write(&mut stream, None, &mut out, options, &cancel, &mut |_| {})
                        .await
                        .expect("it is written");
                    let written = String::from_utf8(out).expect("it is text");
                    assert_eq!(written, expected, "{format:?}, header: {header}");
                }
            }
        }
    }
}
