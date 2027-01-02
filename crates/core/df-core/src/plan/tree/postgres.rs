//! PostgreSQL's plans, read from its JSON output.

use serde_json::{Map, Value};

use super::{PlanNode, list, measured, number, text, unreadable};
use crate::CoreError;

/// Reads the output of `explain (format json)`: a list holding one plan.
pub(in crate::plan) fn parse(json: &str) -> Result<PlanNode, CoreError> {
    let document: Value = serde_json::from_str(json).map_err(|e| unreadable(&e.to_string()))?;
    let Value::Array(mut plans) = document else {
        return Err(unreadable("it is not a list"));
    };
    // A rewrite rule can turn one statement into several plans, or into none.
    if plans.len() != 1 {
        return Err(unreadable(&format!("{} plans instead of 1", plans.len())));
    }
    match plans.remove(0).get_mut("Plan") {
        Some(plan) => node(plan.take()),
        None => Err(unreadable("there is no `Plan`")),
    }
}

fn node(value: Value) -> Result<PlanNode, CoreError> {
    let Value::Object(properties) = value else {
        return Err(unreadable("a node is not an object"));
    };
    require(&properties)?;
    let mut node = PlanNode::default();
    // One pass over the properties keeps the extra ones in the server's order.
    for (name, value) in properties {
        match name.as_str() {
            "Node Type" => node.node_type = text(value),
            "Join Type" => node.join_type = Some(text(value)),
            "Relation Name" => node.relation = Some(text(value)),
            "Index Name" => node.index = Some(text(value)),
            "Alias" => node.alias = Some(text(value)),
            "Sort Key" => node.sort_keys = list(value)?.into_iter().map(text).collect(),
            "Plan Rows" => node.estimated_rows = Some(number(&name, &value)?),
            "Startup Cost" => node.startup_cost = Some(number(&name, &value)?),
            "Total Cost" => node.total_cost = Some(number(&name, &value)?),
            "Actual Rows" => node.actual_rows = measured(&name, &value)?,
            "Actual Total Time" => node.actual_time = measured(&name, &value)?,
            "Actual Loops" => node.loops = measured(&name, &value)?,
            "Plans" => {
                node.children = list(value)?
                    .into_iter()
                    .map(self::node)
                    .collect::<Result<_, _>>()?;
            }
            _ => node.extra.push((name, text(value))),
        }
    }
    Ok(node)
}

/// A node without these would show as an empty name or a cost of zero.
fn require(properties: &Map<String, Value>) -> Result<(), CoreError> {
    for name in ["Node Type", "Plan Rows", "Startup Cost", "Total Cost"] {
        if !properties.contains_key(name) {
            return Err(unreadable(&format!("a node has no `{name}`")));
        }
    }
    Ok(())
}
