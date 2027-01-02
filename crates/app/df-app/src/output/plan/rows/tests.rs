use super::*;

fn node(node_type: &str, children: Vec<PlanNode>) -> PlanNode {
    PlanNode {
        node_type: node_type.into(),
        children,
        ..PlanNode::default()
    }
}

/// Join(Sort(Scan a), Hash(Scan b))
fn tree() -> PlanNode {
    node(
        "Join",
        vec![
            node("Sort", vec![node("Scan a", vec![])]),
            node("Hash", vec![node("Scan b", vec![])]),
        ],
    )
}

fn on_screen(steps: &[Step], collapsed: &[usize]) -> Vec<(usize, String)> {
    visible(steps, &collapsed.iter().copied().collect())
        .into_iter()
        .map(|ix| (steps[ix].depth, steps[ix].operation.clone()))
        .collect()
}

fn rows(expected: &[(usize, &str)]) -> Vec<(usize, String)> {
    expected
        .iter()
        .map(|&(depth, name)| (depth, name.to_owned()))
        .collect()
}

#[test]
fn an_expanded_plan_lists_every_node_in_the_order_of_the_plan() {
    let steps = steps(tree());

    assert_eq!(
        on_screen(&steps, &[]),
        rows(&[
            (0, "Join"),
            (1, "Sort"),
            (2, "Scan a"),
            (1, "Hash"),
            (2, "Scan b"),
        ])
    );
    let descendants: Vec<_> = steps.iter().map(|step| step.descendants).collect();
    assert_eq!(descendants, [4, 1, 0, 1, 0]);
}

#[test]
fn a_collapsed_node_hides_its_subtree_only() {
    let steps = steps(tree());

    assert_eq!(
        on_screen(&steps, &[1]),
        rows(&[(0, "Join"), (1, "Sort"), (1, "Hash"), (2, "Scan b")])
    );
    assert_eq!(on_screen(&steps, &[0, 3]), rows(&[(0, "Join")]));
}

#[test]
fn a_node_reads_as_in_the_text_plan() {
    let step = |node| steps(node).remove(0);
    let scan = step(PlanNode {
        node_type: "Index Scan".into(),
        relation: Some("orders".into()),
        index: Some("orders_pkey".into()),
        alias: Some("o".into()),
        estimated_rows: Some(12.0),
        startup_cost: Some(0.15),
        total_cost: Some(8.1),
        ..PlanNode::default()
    });

    assert_eq!(scan.object, "using orders_pkey on orders o");
    assert_eq!(
        (scan.rows, scan.startup_cost, scan.total_cost),
        ("12".into(), "0.15".into(), "8.10".into())
    );

    let join = step(PlanNode {
        node_type: "Hash Join".into(),
        join_type: Some("Left".into()),
        sort_keys: vec!["a".into(), "b DESC".into()],
        extra: vec![("Plan Width".into(), "8".into())],
        ..PlanNode::default()
    });
    assert_eq!(join.operation, "Hash Join (Left)");
    assert_eq!(join.object, "");
    assert_eq!(
        join.properties,
        [
            ("Sort Key".to_owned(), "a, b DESC".to_owned()),
            ("Plan Width".to_owned(), "8".to_owned()),
        ]
    );

    let named = |relation: Option<&str>, alias: &str| {
        step(PlanNode {
            relation: relation.map(Into::into),
            alias: Some(alias.into()),
            ..PlanNode::default()
        })
        .object
    };
    assert_eq!(named(Some("orders"), "orders"), "on orders");
    assert_eq!(named(None, "recent"), "on recent");
}

#[test]
fn a_figure_the_server_did_not_send_is_an_empty_cell() {
    let step = steps(node("Sort", vec![])).remove(0);

    assert_eq!(
        (step.rows, step.startup_cost, step.total_cost),
        (String::new(), String::new(), String::new())
    );
}

#[test]
fn the_real_figures_are_written_only_for_a_step_that_ran() {
    let mut scan = node("Scan a", vec![node("Scan b", vec![])]);
    scan.actual_rows = Some(0.3333);
    scan.actual_time = Some(1.5);
    scan.loops = Some(3.0);

    let steps = steps(scan);

    let ran = Actual {
        rows: "0.33".into(),
        time: "1.500".into(),
        loops: "3".into(),
    };
    assert_eq!(steps[0].actual, ran);
    assert_eq!(steps[1].actual, Actual::default());
}
