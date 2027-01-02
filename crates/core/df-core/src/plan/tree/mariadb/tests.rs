// Helpers outside `#[test]` functions panic on purpose: a broken sample stops the test.
#![allow(clippy::unwrap_used)]

use super::*;

/// What MariaDB 11.4 answers for a sorted join whose second table is read three times,
/// with the figures rounded.
const JOIN: &str = r#"{
  "query_optimization": {"r_total_time_ms": 1.2},
  "query_block": {
    "select_id": 1,
    "cost": 0.01,
    "r_loops": 1,
    "r_total_time_ms": 0.5,
    "filesort": {
      "sort_key": "o.total desc",
      "r_loops": 1,
      "r_total_time_ms": 0.1,
      "r_output_rows": 6,
      "nested_loop": [
        {
          "table": {
            "table_name": "c",
            "access_type": "range",
            "key": "PRIMARY",
            "used_key_parts": ["id"],
            "r_loops": 1,
            "rows": 3,
            "r_rows": 3,
            "cost": 0.003,
            "r_table_time_ms": 0.02,
            "r_engine_stats": {"pages_accessed": 4}
          }
        },
        {
          "table": {
            "table_name": "o",
            "access_type": "ref",
            "key": "fk_ord_cust",
            "r_loops": 3,
            "rows": 1,
            "r_rows": 2,
            "r_table_time_ms": 0.09
          }
        },
        {
          "table": {
            "table_name": "never",
            "access_type": "ALL",
            "r_loops": 0,
            "rows": 5,
            "r_rows": null,
            "r_engine_stats": {}
          }
        }
      ]
    }
  }
}"#;

#[test]
fn a_join_has_its_tables_under_the_loop_that_reads_them() {
    let root = parse(JOIN).unwrap();

    assert_eq!(
        (root.node_type.as_str(), root.total_cost),
        ("query_block", Some(0.01))
    );
    let sort = &root.children[0];
    assert_eq!(
        (sort.sort_keys.as_slice(), sort.actual_rows),
        (["o.total desc".to_owned()].as_slice(), Some(6.0))
    );
    let tables: Vec<_> = sort.children[0]
        .children
        .iter()
        .map(|t| {
            (
                t.relation.as_deref(),
                t.join_type.as_deref(),
                t.index.as_deref(),
                t.estimated_rows,
            )
        })
        .collect();
    assert_eq!(
        tables,
        [
            (Some("c"), Some("range"), Some("PRIMARY"), Some(3.0)),
            (Some("o"), Some("ref"), Some("fk_ord_cust"), Some(1.0)),
            (Some("never"), Some("ALL"), None, Some(5.0)),
        ]
    );
}

#[test]
fn a_time_is_of_one_loop_and_a_step_that_never_ran_has_none() {
    let root = parse(JOIN).unwrap();
    let tables = &root.children[0].children[0].children;

    let time = tables[1].actual_time.unwrap();
    assert!((time - 0.03).abs() < 1e-9, "{time}");
    assert_eq!(
        (tables[1].actual_rows, tables[1].loops),
        (Some(2.0), Some(3.0))
    );
    assert_eq!(
        (
            tables[2].actual_rows,
            tables[2].actual_time,
            tables[2].loops
        ),
        (None, None, Some(0.0))
    );
}

#[test]
fn what_is_no_step_is_kept_as_text() {
    let root = parse(JOIN).unwrap();
    let table = &root.children[0].children[0].children[0];

    let kept = [
        ("used_key_parts".to_owned(), r#"["id"]"#.to_owned()),
        (
            "r_engine_stats".to_owned(),
            r#"{"pages_accessed":4}"#.to_owned(),
        ),
    ];
    assert_eq!(table.extra, kept);
}

#[test]
fn a_malformed_document_is_an_error() {
    let samples = [
        "not json",
        "[]",
        "{}",
        r#"{"query_block": 1}"#,
        r#"{"query_block": {"cost": "1"}}"#,
    ];
    for sample in samples {
        assert!(
            matches!(parse(sample), Err(CoreError::UnexpectedResult(_))),
            "{sample}"
        );
    }
}
