use df_driver_api::{ColumnInfo, Engine, Param};

use super::*;

fn cell(binary: bool, key: &[(&str, &str)]) -> Cell {
    Cell {
        engine: Engine::Postgres,
        columns: Vec::new(),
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
        let statement = cell(binary, key).open_statement().unwrap();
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
            cell(true, &[("id", "1")])
                .chunk_statement(offset)
                .unwrap()
                .sql,
            format!("select substring(data from {from} for 65536) from cf_blob.t where id = $1")
        );
    }
}

/// A MySQL cell of `column` in a table keyed by `id binary(16)`, found by `key`.
fn mysql_cell(column: &str, binary: bool, key: &str) -> Cell {
    let declared = [("id", "binary(16)"), (column, "longblob")];
    Cell {
        engine: Engine::MySql,
        columns: declared
            .iter()
            .map(|&(name, type_name)| ColumnInfo {
                name: name.into(),
                type_name: type_name.into(),
                nullable: true,
                enum_labels: Vec::new(),
            })
            .collect(),
        table: "`shop`.`t`".to_owned(),
        column: column.to_owned(),
        binary,
        row: RowId(vec![("id".to_owned(), key.to_owned())]),
    }
}

#[test]
fn mysql_sizes_bytes_in_octets_and_the_rest_in_characters() {
    for (binary, size) in [(true, "octet_length"), (false, "char_length")] {
        let statement = mysql_cell("data", binary, "0x00FF")
            .open_statement()
            .unwrap();
        assert_eq!(
            statement.sql,
            format!(
                "select {size}(`data`), substring(`data`, 1, 65536) from `shop`.`t` where `id` = ?"
            )
        );
        assert_eq!(statement.params, [Some(Param::Bytes(vec![0x00, 0xFF]))]);
    }
}

#[test]
fn mysql_chunks_quote_an_odd_column_name() {
    let statement = mysql_cell("Order `of` \"x\"", false, "0x01")
        .chunk_statement(65_536)
        .unwrap();
    assert_eq!(
        statement.sql,
        "select substring(`Order ``of`` \"x\"`, 65537, 65536) from `shop`.`t` where `id` = ?"
    );
}

#[test]
fn a_byte_key_that_is_not_hex_is_refused() {
    let refused = mysql_cell("data", true, "1").open_statement();
    assert!(matches!(refused, Err(CoreError::InvalidHex(column)) if column == "id"));
}

#[test]
fn hex_text_becomes_bytes_again() {
    let postgres = cell(true, &[]);
    assert_eq!(
        postgres.bytes_of("\\x00abFF").ok(),
        Some(vec![0x00, 0xab, 0xff])
    );
    assert_eq!(postgres.bytes_of("\\x").ok(), Some(Vec::new()));
    for wrong in ["00", "0x00", "\\x0", "\\xzz"] {
        assert!(postgres.bytes_of(wrong).is_err(), "{wrong}");
    }
    let mysql = mysql_cell("data", true, "0x01");
    assert_eq!(
        mysql.bytes_of("0x00abFF").ok(),
        Some(vec![0x00, 0xab, 0xff])
    );
    assert!(mysql.bytes_of("\\x00").is_err());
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
