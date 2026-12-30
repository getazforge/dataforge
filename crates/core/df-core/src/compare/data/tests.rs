use df_driver_api::Column;

use super::*;

fn set(columns: &[(&str, &str)], rows: &[&[Option<&str>]]) -> RowSet {
    RowSet {
        columns: columns
            .iter()
            .map(|(name, type_name)| Column {
                name: (*name).to_owned(),
                type_name: (*type_name).to_owned(),
            })
            .collect(),
        rows: rows
            .iter()
            .map(|row| row.iter().map(|v| v.map(str::to_owned)).collect())
            .collect(),
        has_more: false,
    }
}

fn key(name: &str) -> Vec<String> {
    vec![name.to_owned()]
}

#[test]
fn tells_added_removed_and_changed_rows_apart_by_key() {
    let left = set(
        &[("id", "int4"), ("name", "text"), ("old", "text")],
        &[
            &[Some("1"), Some("one"), None],
            &[Some("2"), Some("two"), None],
            &[Some("3"), None, None],
        ],
    );
    // Another column order, and one column on each side only.
    let right = set(
        &[("name", "text"), ("id", "int4"), ("new", "text")],
        &[
            &[Some(""), Some("3"), None],
            &[Some("four"), Some("4"), None],
            &[Some("one"), Some("1"), None],
        ],
    );

    let diff = compare_results(
        (Engine::Postgres, &left),
        (Engine::Postgres, &right),
        &key("id"),
    )
    .unwrap();

    assert_eq!(diff.columns, ["id", "name"]);
    assert_eq!((diff.only_left, diff.only_right), (key("old"), key("new")));
    assert_eq!(
        (diff.added, diff.removed, diff.changed, diff.unchanged),
        (1, 1, 1, 1)
    );
    let shown: Vec<_> = diff
        .rows
        .iter()
        .map(|row| (row.change, row.values[0].clone().unwrap()))
        .collect();
    let expected = [
        (Change::Changed, "3"),
        (Change::Removed, "2"),
        (Change::Added, "4"),
    ];
    assert_eq!(shown, expected.map(|(change, id)| (change, id.to_owned())));
    // NULL is not the empty string.
    assert_eq!(diff.rows[0].differing, [1]);
}

#[test]
fn a_value_printed_differently_by_two_engines_is_the_same() {
    let postgres = set(
        &[
            ("id", "int4"),
            ("ok", "bool"),
            ("bytes", "bytea"),
            ("price", "numeric"),
            ("at", "timestamptz"),
        ],
        &[&[
            Some("1"),
            Some("t"),
            Some("\\x0aff"),
            Some("5.10"),
            Some("2025-01-02 03:04:05+00"),
        ]],
    );
    let mysql = set(
        &[
            ("id", "int"),
            ("ok", "tinyint"),
            ("bytes", "longblob"),
            ("price", "longtext"),
            ("at", "datetime"),
        ],
        &[&[
            Some("1"),
            Some("1"),
            Some("0x0AFF"),
            Some("5.1"),
            Some("2025-01-02 03:04:05.000000"),
        ]],
    );
    let diff = compare_results(
        (Engine::Postgres, &postgres),
        (Engine::MySql, &mysql),
        &key("id"),
    )
    .unwrap();
    assert_eq!((diff.changed, diff.unchanged), (0, 1));
    assert!(!diff.partial);
    let first_page = RowSet {
        has_more: true,
        ..mysql
    };
    let side = (Engine::MySql, &first_page);
    let diff = compare_results(side, side, &key("id")).unwrap();
    assert!(diff.partial);
}

#[test]
fn refuses_a_key_that_is_missing_and_pairs_repeated_keys_in_turn() {
    let rows = set(&[("k", "text")], &[&[Some("a")], &[Some("a")]]);
    let side = (Engine::Sqlite, &rows);
    assert!(matches!(
        compare_results(side, side, &[]),
        Err(CoreError::NoCompareKey)
    ));
    assert!(matches!(
        compare_results(side, side, &key("z")),
        Err(CoreError::UnknownColumn(_))
    ));
    assert_eq!(compare_results(side, side, &key("k")).unwrap().unchanged, 2);
}
