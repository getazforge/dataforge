//! The value panel on MySQL cells, against a real server. They run when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each test works
//! in its own table.

use super::support::{run, session, var};
use super::table::table;
use super::turn::shared_turn;
use df_core::ValuePanel;
use df_core::grid::RowId;
use df_core::value_panel::{CHUNK_SIZE, Content};
use df_driver_api::Engine;

async fn open(table: &str, key: &str, column: &str) -> ValuePanel {
    let session = Box::new(session().await.unwrap());
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let row = RowId(vec![("id".to_owned(), key.to_owned())]);
    ValuePanel::open(session, Engine::MySql, &database, table, row, column)
        .await
        .unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

#[tokio::test]
async fn reads_a_long_blob_in_chunks_byte_for_byte() {
    let _turn = shared_turn().await;
    let definition = "(id int primary key, data longblob)";
    let Some((table, _cleanup, mut other)) = table("panel_blob", definition).await else {
        return;
    };
    // Every byte value, in an order a chunk read from the wrong place would not repeat.
    let stored: Vec<u8> = (0..100 * 1024u32).map(|i| (i % 251) as u8).collect();
    let insert = format!("insert into {table} values (1, 0x{})", hex(&stored));
    run(&mut other, &insert).await;

    let mut panel = open(&table, "1", "data").await;
    let first = stored[..CHUNK_SIZE as usize].to_vec();
    assert_eq!(panel.size_label(), "100 KiB");
    assert_eq!(panel.content(), &Content::Binary(first));
    assert!(panel.has_more());

    panel.load_more().await.unwrap();
    assert_eq!(panel.content(), &Content::Binary(stored));
    assert!(!panel.has_more());
}

#[tokio::test]
async fn sizes_and_chunks_a_long_text_in_characters() {
    let _turn = shared_turn().await;
    let definition = "(id int primary key, body longtext character set utf8mb4)";
    let Some((table, _cleanup, mut other)) = table("panel_text", definition).await else {
        return;
    };
    // Seven characters of one to four bytes each, so no chunk ends where bytes would.
    let unit = "aé€😀ñ中z";
    let stored = unit.repeat(10_000);
    let insert = format!("insert into {table} values (1, repeat('{unit}', 10000))");
    run(&mut other, &insert).await;

    let mut panel = open(&table, "1", "body").await;
    let first: String = stored.chars().take(CHUNK_SIZE as usize).collect();
    assert_eq!(panel.size_label(), "70000 characters");
    assert_eq!(panel.content(), &Content::Text(first));

    panel.load_more().await.unwrap();
    assert_eq!(panel.content(), &Content::Text(stored));
    assert!(!panel.has_more());
}

#[tokio::test]
async fn opens_the_cells_of_a_row_keyed_by_bytes() {
    let _turn = shared_turn().await;
    let definition = "(id binary(16) primary key, data varbinary(8), flags bit(12), \
                      hollow blob, missing longtext, doc json)";
    let Some((table, _cleanup, mut other)) = table("panel_key", definition).await else {
        return;
    };
    // Not UTF-8, so that nothing can pass the key on as text.
    let key = "0x00FF0000000000000000000000000001";
    let insert = format!(
        "insert into {table} values ({key}, 0x00FF41, b'101001010001', '', null, \
         json_array('é'))"
    );
    run(&mut other, &insert).await;

    let cases = [
        ("data", Content::Binary(vec![0x00, 0xFF, 0x41]), "3 B"),
        ("flags", Content::Binary(vec![0x0A, 0x51]), "2 B"),
        ("hollow", Content::Binary(Vec::new()), "0 B"),
        ("missing", Content::Null, "NULL"),
        ("doc", Content::Text("[\"é\"]".to_owned()), "5 characters"),
    ];
    for (column, content, size) in cases {
        let panel = open(&table, key, column).await;
        assert_eq!(panel.content(), &content, "{column}");
        assert_eq!(panel.size_label(), size, "{column}");
        assert!(!panel.has_more(), "{column}");
    }
}

#[tokio::test]
async fn opens_a_row_keyed_by_bits() {
    let _turn = shared_turn().await;
    let definition = "(id bit(64) primary key, label varchar(10))";
    let Some((table, _cleanup, mut other)) = table("panel_bit", definition).await else {
        return;
    };
    // Neighbours above 2^53, which a key read as a float would confuse.
    let insert = format!(
        "insert into {table} values (0x0020000000000000, 'even'), (0x0020000000000001, 'odd')"
    );
    run(&mut other, &insert).await;

    let panel = open(&table, "0x0020000000000001", "label").await;
    assert_eq!(panel.content(), &Content::Text("odd".to_owned()));
}
