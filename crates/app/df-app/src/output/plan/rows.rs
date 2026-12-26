//! A plan tree as the rows of a table: each node followed by the ones under it.

use std::collections::HashSet;

use df_core::plan::PlanNode;

#[cfg(test)]
mod tests;

/// One node of the plan, with its cells already written.
#[derive(Debug, PartialEq)]
pub(super) struct Step {
    pub depth: usize,
    /// How many of the steps that follow are under this one.
    pub descendants: usize,
    pub operation: String,
    /// The relation, index and alias, in the words of PostgreSQL's text plan.
    pub object: String,
    pub rows: String,
    pub startup_cost: String,
    pub total_cost: String,
    /// The sort keys and everything else the server said, name and value.
    pub properties: Vec<(String, String)>,
}

/// Every node, in the order of the server's plan.
pub(super) fn steps(root: PlanNode) -> Vec<Step> {
    let mut steps = Vec::new();
    add(root, 0, &mut steps);
    steps
}

/// The indexes of the steps on screen: all but those under a collapsed one.
pub(super) fn visible(steps: &[Step], collapsed: &HashSet<usize>) -> Vec<usize> {
    let mut visible = Vec::with_capacity(steps.len());
    let mut ix = 0;
    while let Some(step) = steps.get(ix) {
        visible.push(ix);
        ix += 1;
        if collapsed.contains(&visible[visible.len() - 1]) {
            ix += step.descendants;
        }
    }
    visible
}

fn add(node: PlanNode, depth: usize, steps: &mut Vec<Step>) {
    let ix = steps.len();
    let object = object(&node);
    let mut properties = node.extra;
    if !node.sort_keys.is_empty() {
        properties.insert(0, ("Sort Key".to_owned(), node.sort_keys.join(", ")));
    }
    steps.push(Step {
        depth,
        descendants: 0,
        operation: match node.join_type {
            Some(join) => format!("{} ({join})", node.node_type),
            None => node.node_type,
        },
        object,
        rows: figure(node.estimated_rows, 0),
        startup_cost: figure(node.startup_cost, 2),
        total_cost: figure(node.total_cost, 2),
        properties,
    });
    for child in node.children {
        add(child, depth + 1, steps);
    }
    steps[ix].descendants = steps.len() - ix - 1;
}

/// An empty cell for a figure the server did not send.
fn figure(value: Option<f64>, decimals: usize) -> String {
    value.map_or_else(String::new, |value| format!("{value:.decimals$}"))
}

/// `using orders_pkey on orders o`; an alias that only repeats the relation is left out.
fn object(node: &PlanNode) -> String {
    let index = node.index.as_ref().map(|index| format!("using {index}"));
    let relation = node.relation.as_deref();
    let alias = node
        .alias
        .as_deref()
        .filter(|alias| Some(*alias) != relation);
    let on = match (relation, alias) {
        (Some(relation), Some(alias)) => Some(format!("on {relation} {alias}")),
        (Some(name), None) | (None, Some(name)) => Some(format!("on {name}")),
        (None, None) => None,
    };
    index.into_iter().chain(on).collect::<Vec<_>>().join(" ")
}
