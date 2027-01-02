// Helpers outside `#[test]` functions panic on purpose: a broken sample stops the test.
#![allow(clippy::unwrap_used)]

use super::*;

/// Each sample is what MySQL 8.4 answered on the `shop` database.
const JOIN: &str = include_str!("samples/join.json");
const SORT: &str = include_str!("samples/sort.json");
const UNMEASURED_SORT: &str = include_str!("samples/unmeasured_sort.json");
const SCAN: &str = include_str!("samples/scan.json");
const SUBQUERY: &str = include_str!("samples/subquery.json");
const UNION: &str = include_str!("samples/union.json");
const INSERT: &str = include_str!("samples/insert.json");
const DELETE: &str = include_str!("samples/delete.json");

/// The step and every one under it, each with its depth, in the order of the plan.
fn steps(node: &PlanNode) -> Vec<(usize, &str)> {
    let mut all = vec![(0, node.node_type.as_str())];
    for child in &node.children {
        all.extend(steps(child).into_iter().map(|(depth, s)| (depth + 1, s)));
    }
    all
}

fn names(node: &PlanNode) -> (Option<&str>, Option<&str>, Option<&str>) {
    (
        node.relation.as_deref(),
        node.index.as_deref(),
        node.alias.as_deref(),
    )
}

/// Estimated rows, startup cost and total cost.
fn figures(node: &PlanNode) -> (Option<f64>, Option<f64>, Option<f64>) {
    (node.estimated_rows, node.startup_cost, node.total_cost)
}

#[test]
fn a_join_names_the_index_that_reaches_each_table() {
    let join = parse(JOIN).unwrap();

    assert_eq!(
        steps(&join),
        [
            (0, "Nested loop inner join"),
            (1, "Filter: (c.id between 1 and 3)"),
            (2, "Index range scan on c using PRIMARY over (1 <= id <= 3)"),
            (1, "Index lookup on o using fk_ord_cust (customer_id=c.id)"),
        ]
    );
    let lookup = &join.children[1];
    assert_eq!(
        names(lookup),
        (Some("orders"), Some("fk_ord_cust"), Some("o"))
    );
    assert_eq!(
        (
            lookup.estimated_rows.map(f64::round),
            lookup.join_type.as_deref()
        ),
        (Some(2.0), None)
    );
    assert!(lookup.total_cost > Some(0.0));
}

#[test]
fn what_has_no_field_is_kept_as_text_in_the_server_order() {
    let join = parse(JOIN).unwrap();

    let kept: Vec<_> = join.extra.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        kept,
        [
            "query",
            "join_type",
            "query_type",
            "access_type",
            "join_algorithm"
        ]
    );
    assert!(
        join.children[0].children[0]
            .extra
            .contains(&("ranges".to_owned(), r#"["(1 <= id <= 3)"]"#.to_owned()))
    );
}

#[test]
fn a_sort_has_its_keys_and_the_first_row_cost_the_server_gave() {
    let limit = parse(SORT).unwrap();
    let sort = &limit.children[0];

    assert_eq!(sort.sort_keys, ["order_items.quantity DESC"]);
    assert_eq!((sort.startup_cost, sort.total_cost), (None, Some(449.35)));

    let union = parse(UNION).unwrap();
    assert!(union.startup_cost > Some(0.0));
}

#[test]
fn a_scan_without_an_index_names_the_table_only() {
    let filter = parse(SCAN).unwrap();
    let scan = &filter.children[0];

    assert_eq!(scan.node_type, "Table scan on order_items");
    assert_eq!(names(scan), (Some("order_items"), None, None));
}

#[test]
fn a_subquery_of_the_select_list_is_a_child() {
    let filter = parse(SUBQUERY).unwrap();

    assert_eq!(
        steps(&filter),
        [
            (0, "Filter: (c.country = 'DO')"),
            (1, "Table scan on c"),
            (1, "Aggregate: count(0)"),
            (
                2,
                "Covering index lookup on o using fk_ord_cust (customer_id=c.id)"
            ),
        ]
    );
}

#[test]
fn a_union_has_its_selects_under_the_materialization() {
    let scan = parse(UNION).unwrap();

    assert_eq!(scan.children[0].children.len(), 2);
}

#[test]
fn a_node_without_figures_has_none() {
    let sort = parse(UNMEASURED_SORT).unwrap();

    assert_eq!(sort.node_type, "Sort: o.total");
    assert_eq!(figures(&sort), (None, None, None));
    let child = &sort.children[0];
    assert!(child.estimated_rows.is_some(), "{child:?}");
    assert!(child.total_cost.is_some(), "{child:?}");

    let insert = parse(INSERT).unwrap();

    assert_eq!(insert.node_type, "Insert into categories");
    assert_eq!(figures(&insert), (None, None, None));
    assert_eq!(insert.children.len(), 1);
}

#[test]
fn a_step_that_never_ran_has_no_real_figures() {
    let join = parse(
        r#"{"operation": "join", "actual_rows": 0.0, "actual_loops": 1, "actual_last_row_ms": 0.5,
            "inputs": [{"operation": "lookup", "actual_rows": null, "actual_loops": null,
                        "actual_last_row_ms": null}]}"#,
    )
    .unwrap();

    let real = |node: &PlanNode| (node.actual_rows, node.actual_time, node.loops);
    assert_eq!(real(&join), (Some(0.0), Some(0.5), Some(1.0)));
    assert_eq!(real(&join.children[0]), (None, None, None));
}

#[test]
fn a_statement_without_a_plan_tree_is_an_error() {
    let message = parse(DELETE).unwrap_err().to_string();

    assert!(
        message.contains("MySQL gives no plan tree for this statement"),
        "{message}"
    );
}

#[test]
fn a_malformed_document_is_an_error() {
    let samples = [
        "-> Table scan on orders",
        &JOIN[..JOIN.len() / 2],
        "[]",
        r#"{"query_block": {"select_id": 1}}"#,
        r#"{"operation": "x", "estimated_rows": "1"}"#,
        r#"{"operation": "x", "inputs": {}}"#,
        r#"{"operation": "x", "inputs": [1]}"#,
    ];
    for sample in samples {
        assert!(
            matches!(parse(sample), Err(CoreError::UnexpectedResult(_))),
            "{sample}"
        );
    }
}
