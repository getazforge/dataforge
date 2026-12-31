use df_driver_api::{Column, ColumnInfo, Engine, Param, Row};

use super::*;
use crate::test_session::Scripted;
use crate::{TxMode, TxState};

fn row(id: &str) -> Row {
    vec![Some(id.to_owned()), Some("a".to_owned())]
}

/// `t (id key, label)` showing the rows 1 and 2.
fn grid() -> TableGrid {
    let names = ["id", "label"];
    TableGrid {
        session: Box::new(Scripted::default()),
        engine: Engine::Postgres,
        table: "t".into(),
        bare_name: "t".into(),
        key: vec!["id".into()],
        columns: names
            .map(|name| ColumnInfo {
                name: name.into(),
                type_name: "text".into(),
                nullable: true,
                enum_labels: Vec::new(),
            })
            .into(),
        foreign_keys: Vec::new(),
        locator: None,
        filter: String::new(),
        order: String::new(),
        page_size: 10,
        window: super::super::Window {
            columns: names
                .map(|name| Column {
                    name: name.into(),
                    type_name: "text".into(),
                })
                .into(),
            rows: vec![row("1"), row("2")],
            first_row: 0,
            has_more: false,
        },
        shown_query: String::new(),
        locators: Vec::new(),
        pending: Vec::new(),
        failed: None,
        mode: TxMode::Auto,
        state: TxState::Idle,
    }
}

/// The grid on MySQL with `column` declared as `type_name`.
fn mysql_grid(column: usize, type_name: &str) -> TableGrid {
    let mut grid = grid();
    grid.engine = Engine::MySql;
    grid.columns[column].type_name = type_name.into();
    grid
}

fn refused(result: Result<(), CoreError>, column: &str) -> bool {
    matches!(result, Err(CoreError::InvalidHex(name)) if name == column)
}

fn bytes(value: &[u8]) -> Option<Param> {
    Some(Param::Bytes(value.to_vec()))
}

#[test]
fn mysql_sends_the_values_and_keys_of_byte_columns_as_bytes() {
    for type_name in [
        "binary(16)",
        "varbinary(8)",
        "tinyblob",
        "blob",
        "mediumblob",
        "longblob",
        "bit(8)",
    ] {
        let mut grid = mysql_grid(0, type_name);
        grid.columns[1].type_name = type_name.into();
        grid.window.rows[0][0] = Some("0x0A".into());
        grid.edit_cell(0, "label", Some("0x41".into())).unwrap();
        grid.insert_row(vec![("id".into(), None), ("label".into(), None)])
            .unwrap();
        let params: Vec<_> = grid.preview().into_iter().map(|dml| dml.params).collect();
        assert_eq!(
            params,
            [vec![bytes(&[0x41]), bytes(&[0x0A])], vec![None, None]],
            "{type_name}"
        );
    }
}

#[test]
fn mysql_refuses_a_value_that_is_not_hex_for_a_byte_column() {
    let mut grid = mysql_grid(1, "varbinary(8)");
    for value in ["41", "0x4", "0xZZ"] {
        let value = Some(value.to_owned());
        let edit = grid.edit_cell(0, "label", value.clone());
        assert!(refused(edit, "label"), "{value:?}");
        let insert = grid.insert_row(vec![("label".into(), value)]);
        assert!(refused(insert, "label"));
    }
    assert_eq!(grid.pending(), []);
}

#[test]
fn mysql_refuses_a_key_of_bytes_that_is_not_hex() {
    let mut grid = mysql_grid(0, "binary(16)");
    assert!(refused(grid.edit_cell(0, "label", Some("x".into())), "id"));
    assert!(refused(grid.delete_row(0), "id"));
    assert_eq!(grid.pending(), []);
}

#[test]
fn everything_else_is_sent_as_text() {
    let mut sqlite = grid();
    sqlite.engine = Engine::Sqlite;
    sqlite.columns[0].type_name = "blob".into();
    sqlite.columns[1].type_name = "blob".into();
    for mut grid in [sqlite, mysql_grid(1, "text")] {
        grid.edit_cell(0, "label", Some("x".into())).unwrap();
        let text = |v: &str| Some(Param::Text(v.to_owned()));
        assert_eq!(grid.preview()[0].params, [text("x"), text("1")]);
    }
}

#[test]
fn a_pending_value_follows_its_row_and_column() {
    let mut grid = grid();
    assert_eq!(grid.pending_value(1, 1), None);
    grid.edit_cell(1, "label", None).unwrap();
    assert_eq!(grid.pending_value(1, 1), Some(&None));
    assert_eq!(grid.pending_value(0, 1), None);
    assert_eq!(grid.pending_value(1, 0), None);

    grid.window.rows.swap(0, 1);
    assert_eq!(grid.pending_value(0, 1), Some(&None));

    grid.revert(0);
    assert_eq!(grid.pending_value(0, 1), None);
}

#[test]
fn a_cell_outside_the_window_or_of_a_deleted_row_has_none() {
    let mut grid = grid();
    grid.delete_row(0).unwrap();
    assert_eq!(grid.pending_value(0, 1), None);
    assert_eq!(grid.pending_value(9, 1), None);
    assert_eq!(grid.pending_value(0, 9), None);
}
