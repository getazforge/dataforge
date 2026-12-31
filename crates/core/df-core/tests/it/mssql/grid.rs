//! A table tab against a real SQL Server. They run when `DF_TEST_MSSQL_PORT` is set, with
//! the variables of the driver's tests. Each test works in its own table.

use super::support::{DropOnExit, catalog_turn, rows, run, session};
use crate::{clauses, full_text, related};
use df_core::{CoreError, TableGrid, TxMode, TxState};
use df_driver_api::{Engine, Row, Session};
use df_driver_mssql::MssqlSession;

/// Creates `dbo.{name}` of this process and returns it with a second session.
async fn table(id: &str, definition: &str) -> Option<(String, DropOnExit, MssqlSession)> {
    let mut other = session().await?;
    let name = format!("df_grid_{}_{id}", std::process::id());
    let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
    run(&mut other, &format!("create table dbo.{name} {definition}")).await;
    Some((name, cleanup, other))
}

async fn open(table: &str, page_size: usize) -> TableGrid {
    let session = Box::new(session().await.unwrap());
    TableGrid::open(session, Engine::SqlServer, "dbo", table, page_size)
        .await
        .unwrap()
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}

async fn stored(session: &mut MssqlSession, sql: &str) -> Vec<Row> {
    rows(session, sql).await.rows
}

#[tokio::test]
async fn edits_and_deletes_one_of_two_identical_keyless_rows() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("keyless", "(label varchar(20), qty int)").await
    else {
        return;
    };
    let insert = format!("insert into dbo.{table} values ('dup', 1), ('dup', 1), ('dup', 1)");
    run(&mut other, &insert).await;
    let mut grid = open(&table, 10).await;
    grid.edit_cell(0, "qty", Some("99".into())).unwrap();
    grid.delete_row(1).unwrap();
    grid.submit().await.unwrap();

    let sql = format!("select qty from dbo.{table} order by qty");
    assert_eq!(stored(&mut other, &sql).await, [row(&["1"]), row(&["99"])]);
}

#[tokio::test]
async fn refuses_to_change_a_keyless_row_another_session_changed() {
    let _turn = catalog_turn().await;
    let definition = "(label varchar(20), qty int)";
    let Some((table, _cleanup, mut other)) = table("changed", definition).await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} values ('a', 1)"),
    )
    .await;
    let mut grid = open(&table, 10).await;
    let location = format!("select convert(varchar(18), %%physloc%%, 1) from dbo.{table}");
    let before = stored(&mut other, &location).await;
    // The same length, so the row stays where it is.
    run(&mut other, &format!("update dbo.{table} set label = 'b'")).await;
    assert_eq!(stored(&mut other, &location).await, before);

    grid.edit_cell(0, "qty", Some("99".into())).unwrap();
    let refused = grid.submit().await.unwrap_err();

    assert!(
        matches!(refused, CoreError::RowChanged { rows: 0, .. }),
        "{refused:?}"
    );
    let sql = format!("select label, qty from dbo.{table}");
    assert_eq!(stored(&mut other, &sql).await, [row(&["b", "1"])]);
}

#[tokio::test]
async fn finds_a_keyless_row_again_whatever_its_types() {
    let _turn = catalog_turn().await;
    let definition = "(a tinyint, b smallint, c int, d bigint, e bit, f decimal(20,4), \
        g money, h smallmoney, i uniqueidentifier, j date, k time(7), l datetime, \
        m smalldatetime, n datetime2(7), o datetimeoffset(3), p char(4), q varchar(max), \
        r nchar(4), s nvarchar(20), t binary(4), u varbinary(max), v rowversion, \
        w float, x real, y text, z ntext, aa image, bb xml, cc geography, dd int, \
        ee datetime, qty int)";
    let Some((table, _cleanup, mut other)) = table("types", definition).await else {
        return;
    };
    let insert = format!(
        "insert into dbo.{table} (a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q, r, s, \
         t, u, w, x, y, z, aa, bb, cc, qty) values (255, -2, 3, 4, 1, -0.05, 12.34, -1.5, \
         newid(), '2025-01-13', '23:59:59.1234567', '2025-01-13T23:59:59.997', \
         '2025-01-13T10:30:00', '2025-01-13T23:59:59.1234567', \
         '2025-01-13T23:59:59.123+05:30', 'ab', 'Abc  ', N'Ñ', N'✓ ok', 0x01, 0x00FF, \
         0.1, 0.1, 'long', N'long', 0x01, '<a/>', geography::Point(1, 2, 4326), 1)"
    );
    run(&mut other, &insert).await;
    let mut grid = open(&table, 10).await;

    grid.edit_cell(0, "qty", Some("2".into())).unwrap();
    grid.submit().await.unwrap();
    grid.delete_row(0).unwrap();
    grid.submit().await.unwrap();

    assert!(grid.window().rows.is_empty());
}

#[tokio::test]
async fn pages_a_table_by_its_key_from_both_ends() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("pages", "([Order Id] int primary key)").await
    else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1), (2), (3), (4), (5)");
    run(&mut other, &insert).await;
    let mut grid = open(&table, 2).await;
    assert_eq!(grid.row_counter(), "1-2 of 3+");
    grid.goto_row(3).await.unwrap();
    assert_eq!(grid.window().rows, [row(&["3"]), row(&["4"])]);
    grid.goto_row(5).await.unwrap();
    assert_eq!(grid.window().rows, [row(&["4"]), row(&["5"])]);
    grid.apply("[Order Id] > 1", "[Order Id] desc")
        .await
        .unwrap();
    assert_eq!(grid.window().rows, [row(&["5"]), row(&["4"])]);
    assert_eq!(grid.count().await.unwrap(), 4);
}

#[tokio::test]
async fn stores_bytes_of_a_binary_key_and_column() {
    let _turn = catalog_turn().await;
    let definition = "(id varbinary(4) primary key, data varbinary(8), label nvarchar(10))";
    let Some((table, _cleanup, mut other)) = table("bytes", definition).await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} (id) values (0x00FF)"),
    )
    .await;
    let mut grid = open(&table, 10).await;
    grid.edit_cell(0, "data", Some("0x41".into())).unwrap();
    grid.edit_cell(0, "label", Some("Ñandú ✓".into())).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("0x01".into())),
        ("data".into(), None),
    ])
    .unwrap();
    grid.submit().await.unwrap();

    assert_eq!(
        grid.window().rows,
        [
            vec![
                Some("0x00FF".into()),
                Some("0x41".into()),
                Some("Ñandú ✓".into())
            ],
            vec![Some("0x01".into()), None, None],
        ]
        .map(Vec::from)
    );
}

#[tokio::test]
async fn a_failed_submit_in_an_open_transaction_keeps_the_earlier_one() {
    let _turn = catalog_turn().await;
    let definition = "(id int primary key, qty int check (qty > 0))";
    let Some((table, _cleanup, mut other)) = table("savepoint", definition).await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} values (1, 1), (2, 2)"),
    )
    .await;
    let mut grid = open(&table, 10).await;
    grid.set_tx_mode(TxMode::Manual);
    grid.edit_cell(0, "qty", Some("10".into())).unwrap();
    grid.submit().await.unwrap();

    grid.edit_cell(1, "qty", Some("20".into())).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("3".into())),
        ("qty".into(), Some("-1".into())),
    ])
    .unwrap();
    assert!(grid.submit().await.is_err());
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    grid.commit().await.unwrap();

    let sql = format!("select id, qty from dbo.{table} order by id");
    assert_eq!(
        stored(&mut other, &sql).await,
        [row(&["1", "10"]), row(&["2", "2"])]
    );
}

#[tokio::test]
async fn a_rollback_discards_what_was_submitted() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("rollback", "(qty int)").await else {
        return;
    };
    run(&mut other, &format!("insert into dbo.{table} values (1)")).await;
    let mut grid = open(&table, 10).await;
    grid.set_tx_mode(TxMode::Manual);
    grid.edit_cell(0, "qty", Some("5".into())).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(grid.window().rows, [row(&["5"])]);
    grid.rollback().await.unwrap();

    assert_eq!(grid.window().rows, [row(&["1"])]);
}

#[tokio::test]
async fn a_read_that_loses_the_transaction_says_so_at_once() {
    let _turn = catalog_turn().await;
    let definition = "(id int primary key, qty int)";
    let Some((table, _cleanup, mut other)) = table("read", definition).await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} values (1, 1)"),
    )
    .await;
    let mut grid = open(&table, 10).await;
    grid.set_tx_mode(TxMode::Manual);
    grid.edit_cell(0, "qty", Some("10".into())).unwrap();
    grid.submit().await.unwrap();

    let lost = grid.apply("qty = 'abc'", "").await;
    assert!(
        matches!(lost, Err(CoreError::RolledBackByServer(_))),
        "{lost:?}"
    );
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert_eq!(grid.filter(), "");
    assert_eq!(grid.window().rows[0][1].as_deref(), Some("1"));

    // Outside a transaction the failure is only the statement's.
    let failed = grid.apply("qty = 'abc'", "").await;
    assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
    let sql = format!("select id, qty from dbo.{table}");
    assert_eq!(stored(&mut other, &sql).await, [row(&["1", "1"])]);
}

#[tokio::test]
async fn a_text_is_found_in_any_column() {
    let _turn = catalog_turn().await;
    let Some(mut session) = session().await else {
        return;
    };
    let table = format!("df_text_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table dbo.{table}")]);
    for sql in [
        format!(
            "create table dbo.{table} (id int, note nvarchar(20), raw varbinary(9), v rowversion)"
        ),
        format!("insert into dbo.{table} {}", full_text::ROWS),
    ] {
        run(&mut session, &sql).await;
    }
    full_text::check(Engine::SqlServer, &mut session, "dbo", &table).await;
}

#[tokio::test]
async fn rows_are_ordered_and_filtered_from_the_grid() {
    let _turn = catalog_turn().await;
    let Some(mut session) = session().await else {
        return;
    };
    let table = format!("df_clauses_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table dbo.{table}")]);
    for sql in clauses::script(&format!("dbo.{table}"), "[Full Name]") {
        run(&mut session, &sql).await;
    }
    clauses::check(Engine::SqlServer, open(&table, 10).await).await;
}

#[tokio::test]
async fn foreign_keys_are_followed_from_both_ends() {
    let _turn = catalog_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let [parent, child] = ["to", "from"].map(|end| format!("df_rel_{}_{end}", std::process::id()));
    let [to, from] = [&parent, &child].map(|table| format!("dbo.{table}"));
    let _cleanup = DropOnExit::new([format!("table {from}"), format!("table {to}")]);
    for sql in related::script(&to, &from, ("varbinary(4)", "0x00FF", "0x01")) {
        run(&mut other, &sql).await;
    }
    let open = async || Box::new(session().await.unwrap()) as Box<dyn Session>;
    related::check(Engine::SqlServer, "dbo", (&parent, &child), open).await;
}
