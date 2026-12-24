use df_driver_api::Param;

use super::*;

fn cell(binary: bool, key: &[(&str, &str)]) -> Cell {
    Cell {
        table: "cf_blob.t".to_owned(),
        column: "data".to_owned(),
        binary,
        row: RowId(
            key.iter()
                .map(|(c, v)| ((*c).to_owned(), (*v).to_owned()))
                .collect(),
        ),
    }
}

#[test]
fn sizes_read_in_binary_units() {
    let cases = [
        (0, "0 B"),
        (1023, "1023 B"),
        (1024, "1 KiB"),
        (1536, "1.5 KiB"),
        (1_048_575, "1 MiB"),
        (1_048_576, "1 MiB"),
        (3_500_000, "3.3 MiB"),
    ];
    for (bytes, shown) in cases {
        assert_eq!(human_size(bytes), shown, "{bytes} bytes");
    }
}

#[test]
fn the_opening_statement_reads_the_size_and_binds_the_key() {
    let single: &[(&str, &str)] = &[("id", "1")];
    let composite: &[(&str, &str)] = &[("id", "1"), ("Part", "it's")];
    let cases = [
        (
            true,
            single,
            "select octet_length(data), substring(data from 1 for 65536) from cf_blob.t where id = $1",
        ),
        (
            false,
            composite,
            "select length(data::text), substr(data::text, 1, 65536) from cf_blob.t where id = $1 and \"Part\" = $2",
        ),
    ];
    for (binary, key, sql) in cases {
        let statement = cell(binary, key).open_statement();
        assert_eq!(statement.sql, sql);
        let values: Vec<_> = key
            .iter()
            .map(|(_, v)| Some(Param::Text((*v).to_owned())))
            .collect();
        assert_eq!(statement.params, values);
    }
}

#[test]
fn chunks_follow_each_other_to_the_end_of_the_value() {
    // A value of two and a half chunks: its start, middle and end.
    for (offset, from) in [(0, 1), (65_536, 65_537), (131_072, 131_073)] {
        assert_eq!(
            cell(true, &[("id", "1")]).chunk_statement(offset).sql,
            format!("select substring(data from {from} for 65536) from cf_blob.t where id = $1")
        );
    }
}

#[test]
fn hex_text_becomes_bytes_again() {
    assert_eq!(bytes_of("\\x00abFF").ok(), Some(vec![0x00, 0xab, 0xff]));
    assert_eq!(bytes_of("\\x").ok(), Some(Vec::new()));
    for wrong in ["00", "\\x0", "\\xzz"] {
        assert!(bytes_of(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_hex_view_shows_positions_bytes_and_ascii() {
    let bytes: Vec<u8> = (b'A'..=b'Q').chain([0]).collect();
    assert_eq!(
        hex_view(&bytes, 0x10000),
        "00010000  41 42 43 44 45 46 47 48 49 4a 4b 4c 4d 4e 4f 50  ABCDEFGHIJKLMNOP\n\
         00010010  51 00                                            Q.\n"
    );
}
