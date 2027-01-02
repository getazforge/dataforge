// Helpers outside `#[test]` functions panic on purpose: a broken sample stops the test.
#![allow(clippy::unwrap_used)]

use df_driver_api::{ConnectionConfig, SslMode};

use super::*;
use crate::TxMode;
use crate::test_session::Scripted;

/// A nested loop over two index scans, as PostgreSQL wrote it.
const JOIN: &str = r#"[
  {
    "Plan": {
      "Node Type": "Nested Loop",
      "Parallel Aware": false,
      "Join Type": "Inner",
      "Startup Cost": 0.70,
      "Total Cost": 16.74,
      "Plan Rows": 1,
      "Plan Width": 1055,
      "Inner Unique": true,
      "Plans": [
        {
          "Node Type": "Index Scan",
          "Parent Relationship": "Outer",
          "Index Name": "orders_pkey",
          "Relation Name": "orders",
          "Alias": "o",
          "Startup Cost": 0.42,
          "Total Cost": 8.44,
          "Plan Rows": 1,
          "Index Cond": "(id = 1)"
        },
        {
          "Node Type": "Index Scan",
          "Parent Relationship": "Inner",
          "Index Name": "customers_pkey",
          "Relation Name": "customers",
          "Alias": "c",
          "Startup Cost": 0.29,
          "Total Cost": 8.30,
          "Plan Rows": 1,
          "Index Cond": "(id = o.customer_id)"
        }
      ]
    }
  }
]"#;

/// A sort over a CTE: the CTE and a subquery are subplans of the sort.
const SORTED_CTE: &str = r#"[
  {
    "Plan": {
      "Node Type": "Sort",
      "Startup Cost": 24030.83,
      "Total Cost": 24280.83,
      "Plan Rows": 100000,
      "Sort Key": ["x.id DESC", "x.customer_id"],
      "Plans": [
        {
          "Node Type": "Seq Scan",
          "Parent Relationship": "InitPlan",
          "Subplan Name": "CTE x",
          "Relation Name": "orders",
          "Alias": "orders",
          "Startup Cost": 0.00,
          "Total Cost": 4637.00,
          "Plan Rows": 100000
        },
        {
          "Node Type": "Aggregate",
          "Parent Relationship": "InitPlan",
          "Subplan Name": "InitPlan 2",
          "Startup Cost": 2250.00,
          "Total Cost": 2250.01,
          "Plan Rows": 1,
          "Plans": [
            {
              "Node Type": "CTE Scan",
              "Parent Relationship": "Outer",
              "CTE Name": "x",
              "Alias": "x_1",
              "Startup Cost": 0.00,
              "Total Cost": 2000.00,
              "Plan Rows": 100000
            }
          ]
        },
        {
          "Node Type": "CTE Scan",
          "Parent Relationship": "Outer",
          "CTE Name": "x",
          "Alias": "x",
          "Startup Cost": 0.00,
          "Total Cost": 2000.00,
          "Plan Rows": 100000
        }
      ]
    }
  }
]"#;

fn pairs(extra: &[(String, String)]) -> Vec<(&str, &str)> {
    extra
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

#[test]
fn a_join_has_its_scans_as_children() {
    let join = parse(JOIN).unwrap();

    assert_eq!(join.node_type, "Nested Loop");
    assert_eq!(join.join_type.as_deref(), Some("Inner"));
    assert_eq!(join.estimated_rows, Some(1.0));
    assert_eq!(
        (join.startup_cost, join.total_cost),
        (Some(0.70), Some(16.74))
    );
    let scans: Vec<_> = join
        .children
        .iter()
        .map(|c| {
            (
                c.node_type.as_str(),
                c.relation.as_deref(),
                c.index.as_deref(),
                c.alias.as_deref(),
                c.total_cost,
            )
        })
        .collect();
    assert_eq!(
        scans,
        [
            (
                "Index Scan",
                Some("orders"),
                Some("orders_pkey"),
                Some("o"),
                Some(8.44)
            ),
            (
                "Index Scan",
                Some("customers"),
                Some("customers_pkey"),
                Some("c"),
                Some(8.30)
            ),
        ]
    );
}

#[test]
fn what_has_no_field_is_kept_as_text_in_the_server_order() {
    let join = parse(JOIN).unwrap();

    assert_eq!(
        pairs(&join.extra),
        [
            ("Parallel Aware", "false"),
            ("Plan Width", "1055"),
            ("Inner Unique", "true"),
        ]
    );
    assert_eq!(
        pairs(&join.children[0].extra),
        [("Parent Relationship", "Outer"), ("Index Cond", "(id = 1)")]
    );
}

#[test]
fn a_node_that_reads_nothing_has_no_relation_and_keeps_its_sort_keys() {
    let sort = parse(SORTED_CTE).unwrap();

    assert_eq!(sort.node_type, "Sort");
    assert_eq!(sort.sort_keys, ["x.id DESC", "x.customer_id"]);
    assert_eq!(
        (sort.relation, sort.index, sort.alias, sort.join_type),
        (None, None, None, None)
    );
}

#[test]
fn subplans_are_children_named_in_their_properties() {
    let sort = parse(SORTED_CTE).unwrap();

    let names: Vec<_> = sort.children.iter().map(|c| c.node_type.as_str()).collect();
    assert_eq!(names, ["Seq Scan", "Aggregate", "CTE Scan"]);
    assert!(pairs(&sort.children[0].extra).contains(&("Subplan Name", "CTE x")));
    let aggregate = &sort.children[1];
    assert_eq!(aggregate.children[0].alias.as_deref(), Some("x_1"));
    assert!(pairs(&aggregate.children[0].extra).contains(&("CTE Name", "x")));
}

#[test]
fn output_that_is_not_one_complete_plan_is_an_error() {
    let samples = [
        "Seq Scan on orders",
        "{}",
        "[]",
        r#"[{"Plan": {}}, {"Plan": {}}]"#,
        r#"[{"Utility": 1}]"#,
        r#"[{"Plan": {"Node Type": "Result"}}]"#,
        r#"[{"Plan": {"Node Type": "Result", "Plan Rows": "1", "Startup Cost": 0, "Total Cost": 0}}]"#,
    ];
    for sample in samples {
        assert!(
            matches!(parse(sample), Err(CoreError::UnexpectedResult(_))),
            "{sample}"
        );
    }
}

#[tokio::test]
async fn an_engine_without_a_tree_is_refused_before_anything_is_sent() {
    for engine in [Engine::MariaDb, Engine::Sqlite, Engine::MongoDb] {
        let config = ConnectionConfig {
            name: "scripted".to_owned(),
            engine,
            host: String::new(),
            host_addr: None,
            port: 0,
            user: None,
            database: String::new(),
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        };
        let mut tab = QueryTab::new(Box::new(Scripted::default()), &config, TxMode::Manual);

        let refused = plan_tree(engine, &mut tab, "select 1").await;

        assert!(
            matches!(refused, Err(CoreError::UnsupportedPlanTree(e)) if e == engine),
            "{refused:?}"
        );
        assert_eq!(tab.take_sent(), Vec::<String>::new());
    }
}
