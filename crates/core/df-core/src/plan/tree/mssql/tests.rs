// Helpers outside `#[test]` functions panic on purpose: a broken sample stops the test.
#![allow(clippy::unwrap_used)]

use super::*;

// Written by SQL Server 2022 for statements on the seeded `shop` database.
const TOP: &str = include_str!("samples/top.xml");
const JOIN: &str = include_str!("samples/join.xml");
const SEEK: &str = include_str!("samples/seek.xml");

fn value<'a>(node: &'a PlanNode, name: &str) -> Option<&'a str> {
    node.extra
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn the_statement_is_the_root_over_a_top_n_sort() {
    let root = parse(TOP).unwrap();

    assert_eq!(root.node_type, "SELECT");
    assert_eq!(
        (root.estimated_rows, root.total_cost),
        (Some(1.0), Some(0.0789985))
    );
    assert_eq!(root.startup_cost, None);
    let [sort] = root.children.as_slice() else {
        panic!("{root:#?}");
    };
    assert_eq!(sort.node_type, "Sort");
    assert_eq!(value(sort, "LogicalOp"), Some("TopN Sort"));
    assert_eq!(
        (sort.estimated_rows, sort.total_cost),
        (Some(1.0), Some(0.0789985))
    );
    assert_eq!(sort.startup_cost, None);
    assert_eq!(sort.sort_keys, ["name"]);
    // The sort reads nothing itself: the objects are those of the operators under it.
    assert_eq!((&sort.relation, &sort.index), (&None, &None));
}

#[test]
fn a_join_has_its_inputs_as_children_with_their_own_objects() {
    let root = parse(JOIN).unwrap();

    let join = &root.children[0];
    assert_eq!(join.node_type, "Nested Loops");
    assert_eq!(value(join, "LogicalOp"), Some("Inner Join"));
    assert_eq!(join.relation, None);
    let [sort, customers] = join.children.as_slice() else {
        panic!("{join:#?}");
    };
    assert_eq!(sort.sort_keys, ["status DESC", "id"]);
    let orders = &sort.children[0];
    assert_eq!(orders.node_type, "Clustered Index Seek");
    assert_eq!(orders.relation.as_deref(), Some("orders"));
    assert_eq!(orders.alias.as_deref(), Some("o"));
    assert_eq!(value(orders, "Schema"), Some("sales"));
    assert_eq!(customers.relation.as_deref(), Some("customers"));
    assert!(customers.index.as_deref().unwrap().starts_with("PK__"));
}

#[test]
fn an_index_seek_names_its_index_without_brackets() {
    let root = parse(SEEK).unwrap();

    let seek = &root.children[0];
    assert_eq!(seek.node_type, "Index Seek");
    assert_eq!(seek.relation.as_deref(), Some("orders"));
    assert_eq!(seek.index.as_deref(), Some("ix_orders_status_date"));
    assert_eq!(seek.alias, None);
    assert!(seek.children.is_empty());
}

fn showplan(statements: &str) -> String {
    format!(
        "<ShowPlanXML xmlns=\"http://schemas.microsoft.com/sqlserver/2004/07/showplan\">\
         <BatchSequence><Batch><Statements>{statements}</Statements></Batch></BatchSequence>\
         </ShowPlanXML>"
    )
}

#[test]
fn a_statement_without_operators_is_a_root_alone() {
    let root = parse(&showplan("<StmtSimple StatementType=\"USE DATABASE\"/>")).unwrap();

    assert_eq!(root.node_type, "USE DATABASE");
    assert!(root.children.is_empty());
}

#[test]
fn what_is_not_one_simple_statement_is_an_error() {
    for xml in [
        "not xml".to_owned(),
        showplan(""),
        showplan("<StmtSimple/><StmtSimple/>"),
        showplan("<StmtCond/>"),
        showplan("<StmtSimple><QueryPlan><RelOp/></QueryPlan></StmtSimple>"),
    ] {
        let read = parse(&xml);
        assert!(
            matches!(read, Err(CoreError::UnexpectedResult(_))),
            "{xml}: {read:?}"
        );
    }
}

#[test]
fn a_doubled_bracket_is_one() {
    assert_eq!(unquoted("[a]]b]"), "a]b");
    assert_eq!(unquoted("plain"), "plain");
}

#[test]
fn transactions_and_second_statements_are_refused() {
    for statement in [
        "commit",
        "-- c\n ROLLBACK",
        "begin transaction",
        "select 1; select 2",
    ] {
        assert!(check(statement).is_err(), "{statement}");
    }
    for statement in ["delete from sales.orders;", "begin select 1 end"] {
        assert!(check(statement).is_ok(), "{statement}");
    }
}
