//! The text and parameters of the statements a submit sends.

use df_driver_api::Column;

use super::*;
use crate::grid::edit::RowId;
use crate::grid::{TableGrid, Window};
use crate::test_session::Scripted;
use crate::{TxMode, TxState};

fn text(value: &str) -> Value {
    Some(value.to_owned())
}

/// What the cells of a change are set to.
fn values(cells: &[(&str, Option<&str>)]) -> Vec<(String, Staged)> {
    let staged = |value: &Option<&str>| value.map(str::to_owned).into();
    cells
        .iter()
        .map(|(column, value)| ((*column).to_owned(), staged(value)))
        .collect()
}

fn param(value: &str) -> Option<Param> {
    Some(Param::Text(value.to_owned()))
}

fn columns(declared: &[(&str, &str)]) -> Vec<ColumnInfo> {
    declared
        .iter()
        .map(|&(name, type_name)| ColumnInfo {
            name: name.into(),
            type_name: type_name.into(),
            nullable: true,
            enum_labels: Vec::new(),
        })
        .collect()
}

fn row(pairs: &[(&str, &str)]) -> RowId {
    RowId(
        pairs
            .iter()
            .map(|(c, v)| ((*c).to_owned(), (*v).to_owned()))
            .collect(),
    )
}

#[test]
fn an_update_sets_values_and_finds_the_row_by_its_id() {
    let change = Change::Update {
        row: row(&[("id", "1"), ("Part", "x")]),
        set: values(&[("label", Some("it's")), ("qty", None)]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::Postgres, "catalog.t", &[], &change);
    assert_eq!(
        dml.sql,
        "update catalog.t set label = $1, qty = $2 where id = $3 and \"Part\" = $4"
    );
    assert_eq!(dml.params, [param("it's"), None, param("1"), param("x")]);
}

#[test]
fn inserts_and_deletes_bind_every_value() {
    let insert = Change::Insert {
        values: values(&[("id", Some("4")), ("label", Some("four"))]),
    };
    let dml = statement(Engine::Postgres, "t", &[], &insert);
    assert_eq!(dml.sql, "insert into t (id, label) values ($1, $2)");
    assert_eq!(dml.params, [param("4"), param("four")]);

    let delete = Change::Delete {
        row: row(&[("ctid", "(0,1)")]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::Postgres, "t", &[], &delete);
    assert_eq!(dml.sql, "delete from t where ctid = $1");
    assert_eq!(dml.params, [param("(0,1)")]);
}

#[test]
fn a_row_without_values_takes_the_defaults() {
    let dml = statement(
        Engine::Postgres,
        "t",
        &[],
        &Change::Insert { values: Vec::new() },
    );
    assert_eq!(dml.sql, "insert into t default values");
}

#[test]
fn mysql_quotes_in_backticks_and_leaves_placeholders_unnumbered() {
    let id = row(&[("id", "7"), ("Part", "x")]);
    let update = Change::Update {
        row: id.clone(),
        set: values(&[("order", Some("a")), ("qty", None)]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::MySql, "`shop`.`t`", &[], &update);
    assert_eq!(
        dml.sql,
        "update `shop`.`t` set `order` = ?, `qty` = ? where `id` = ? and `Part` = ?"
    );
    assert_eq!(dml.params, [param("a"), None, param("7"), param("x")]);

    let dml = statement(
        Engine::MySql,
        "`shop`.`t`",
        &[],
        &Change::Delete {
            row: id,
            seen: Vec::new(),
        },
    );
    assert_eq!(
        dml.sql,
        "delete from `shop`.`t` where `id` = ? and `Part` = ?"
    );
    assert_eq!(dml.params, [param("7"), param("x")]);
}

#[test]
fn mysql_inserts_bind_every_value_or_take_the_defaults() {
    let insert = Change::Insert {
        values: values(&[("id", Some("4")), ("label", Some("four"))]),
    };
    let dml = statement(Engine::MySql, "`t`", &[], &insert);
    assert_eq!(dml.sql, "insert into `t` (`id`, `label`) values (?, ?)");

    let empty = Change::Insert { values: Vec::new() };
    let dml = statement(Engine::MySql, "`t`", &[], &empty);
    assert_eq!(dml.sql, "insert into `t` () values ()");
}

#[test]
fn sql_server_quotes_in_brackets_and_leaves_numbering_to_the_driver() {
    let update = Change::Update {
        row: row(&[("id", "7"), ("a]b", "x")]),
        set: values(&[("order", Some("a")), ("qty", None)]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::SqlServer, "[dbo].[t]", &[], &update);
    assert_eq!(
        dml.sql,
        "update [dbo].[t] set [order] = ?, [qty] = ? where [id] = ? and [a]]b] = ?"
    );
    assert_eq!(dml.params, [param("a"), None, param("7"), param("x")]);

    let empty = Change::Insert { values: Vec::new() };
    let dml = statement(Engine::SqlServer, "[t]", &[], &empty);
    assert_eq!(dml.sql, "insert into [t] default values");
}

#[test]
fn sql_server_finds_a_keyless_row_by_its_location_as_bytes() {
    let delete = Change::Delete {
        row: row(&[(PHYSLOC, "0x2001000001000000")]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::SqlServer, "[t]", &[], &delete);
    assert_eq!(
        dml.sql,
        "delete from [t] where %%physloc%% = convert(binary(8), ?, 1)"
    );
    assert_eq!(dml.params, [param("0x2001000001000000")]);
}

#[test]
fn sqlite_numbers_its_placeholders_with_a_question_mark() {
    let change = Change::Update {
        row: row(&[("rowid", "1")]),
        set: values(&[("qty", Some("99"))]),
        seen: Vec::new(),
    };
    let dml = statement(Engine::Sqlite, "main.t", &[], &change);
    assert_eq!(dml.sql, "update main.t set qty = ?1 where rowid = ?2");
}

#[test]
fn byte_columns_bind_the_bytes_of_their_hex_and_the_rest_bind_text() {
    let change = Change::Update {
        row: row(&[("id", "0x00FF")]),
        set: values(&[
            ("data", Some("0x41")),
            ("empty", Some("0x")),
            ("cleared", None),
            ("label", Some("0x41")),
        ]),
        seen: Vec::new(),
    };
    let columns = columns(&[
        ("id", "bit(16)"),
        ("data", "varbinary(8)"),
        ("empty", "blob"),
        ("cleared", "binary(4)"),
        ("label", "text"),
    ]);
    for engine in [Engine::MySql, Engine::MariaDb] {
        let dml = statement(engine, "`t`", &columns, &change);
        assert_eq!(
            dml.sql,
            "update `t` set `data` = ?, `empty` = ?, `cleared` = ?, `label` = ? \
         where `id` = cast(conv(hex(?), 16, 10) as unsigned)"
        );
        let bytes = |b: &[u8]| Some(Param::Bytes(b.to_vec()));
        assert_eq!(
            dml.params,
            [
                bytes(&[0x41]),
                bytes(&[]),
                None,
                param("0x41"),
                bytes(&[0x00, 0xFF]),
            ]
        );
    }
}

/// A column of a keyless row: name, declared type, result type and shown value.
type Shown<'a> = (&'a str, &'a str, &'a str, Value);

/// A keyless table of one row on `engine`, whose locator has the name and value given.
fn keyless(engine: Engine, locator: (&str, &str), cells: &[Shown]) -> TableGrid {
    let declared: Vec<_> = cells.iter().map(|c| (c.0, c.1)).collect();
    TableGrid {
        session: Box::new(Scripted::default()),
        engine,
        table: "t".into(),
        bare_name: "t".into(),
        key: Vec::new(),
        columns: columns(&declared),
        foreign_keys: Vec::new(),
        locator: Some(locator.0.into()),
        filter: String::new(),
        order: String::new(),
        page_size: 10,
        window: Window {
            columns: cells
                .iter()
                .map(|c| Column {
                    name: c.0.into(),
                    type_name: c.2.into(),
                })
                .collect(),
            rows: vec![cells.iter().map(|c| c.3.clone()).collect()],
            first_row: 0,
            has_more: false,
        },
        shown_query: String::new(),
        locators: vec![locator.1.into()],
        pending: Vec::new(),
        failed: None,
        mode: TxMode::Auto,
        state: TxState::Idle,
    }
}

/// The update of `label` and the delete of the grid's row.
fn update_and_delete(mut grid: TableGrid) -> [Dml; 2] {
    grid.edit_cell(0, "label", text("new")).unwrap();
    let update = grid.preview().remove(0);
    grid.delete_row(0).unwrap();
    [update, grid.preview().remove(0)]
}

#[test]
fn postgres_finds_a_keyless_row_by_its_location_and_values() {
    let grid = keyless(
        Engine::Postgres,
        ("ctid", "(0,1)"),
        &[
            ("label", "text", "text", text("a")),
            ("note", "text", "text", None),
            ("Data", "bytea", "bytea", text("\\x41")),
            ("ratio", "double precision", "float8", text("0.5")),
        ],
    );
    let [update, delete] = update_and_delete(grid);
    assert_eq!(
        update.sql,
        "update t set label = $1 where ctid = $2 and label is not distinct from $3 \
         and note is not distinct from $4 and \"Data\" is not distinct from $5"
    );
    let seen = [param("(0,1)"), param("a"), None, param("\\x41")];
    assert_eq!(update.params[0], param("new"));
    assert_eq!(update.params[1..], seen);
    assert_eq!(
        delete.sql,
        "delete from t where ctid = $1 and label is not distinct from $2 \
         and note is not distinct from $3 and \"Data\" is not distinct from $4"
    );
    assert_eq!(delete.params, seen);
}

#[test]
fn sqlite_compares_a_keyless_rows_values_as_text_and_blobs_as_literals() {
    let grid = keyless(
        Engine::Sqlite,
        ("rowid", "1"),
        &[
            ("label", "text", "text", text("a")),
            ("note", "", "", None),
            ("data", "blob", "blob", text("X'41'")),
            ("ratio", "real", "real", text("0.5")),
        ],
    );
    let [update, delete] = update_and_delete(grid);
    assert_eq!(
        update.sql,
        "update t set label = ?1 where rowid = ?2 and cast(label as text) is ?3 \
         and cast(note as text) is ?4 and (quote(data) is ?5 or data is ?5)"
    );
    let seen = [param("1"), param("a"), None, param("X'41'")];
    assert_eq!(update.params[1..], seen);
    assert_eq!(
        delete.sql,
        "delete from t where rowid = ?1 and cast(label as text) is ?2 \
         and cast(note as text) is ?3 and (quote(data) is ?4 or data is ?4)"
    );
    assert_eq!(delete.params, seen);
}

#[test]
fn sql_server_binds_each_value_of_a_keyless_row_twice() {
    let grid = keyless(
        Engine::SqlServer,
        (PHYSLOC, "0x2001000001000000"),
        &[
            ("label", "nvarchar(5)", "nvarchar", text("a")),
            ("at", "datetime", "datetime", None),
            ("data", "varbinary(8)", "varbinary", text("0x41")),
            ("ratio", "float", "float", text("0.5")),
        ],
    );
    let [update, delete] = update_and_delete(grid);
    let filter = "%%physloc%% = convert(binary(8), ?, 1) \
                  and ([label] = ? or ([label] is null and ? is null)) \
                  and ([at] = convert(datetime, ?, 121) or ([at] is null and ? is null)) \
                  and ([data] = ? or ([data] is null and ? is null))";
    assert_eq!(
        update.sql,
        format!("update t set [label] = ? where {filter}")
    );
    assert_eq!(delete.sql, format!("delete from t where {filter}"));
    let bytes = Some(Param::Bytes(vec![0x41]));
    let seen = [
        param("0x2001000001000000"),
        param("a"),
        param("a"),
        None,
        None,
        bytes.clone(),
        bytes,
    ];
    assert_eq!(update.params[1..], seen);
    assert_eq!(delete.params, seen);
}

#[test]
fn a_keyless_row_with_nothing_to_compare_is_found_by_its_location_alone() {
    let mut grid = keyless(
        Engine::Postgres,
        ("ctid", "(0,1)"),
        &[("ratio", "real", "float4", text("0.5"))],
    );
    grid.delete_row(0).unwrap();
    assert_eq!(grid.preview()[0].sql, "delete from t where ctid = $1");
}
