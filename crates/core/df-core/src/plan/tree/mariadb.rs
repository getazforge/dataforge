//! MariaDB's plans, read from the JSON output of `analyze`: steps nested by name, each an
//! object, or a list of objects that hold one step each.

use serde_json::{Map, Value};

use super::{PlanNode, measured, number, text, unreadable};
use crate::CoreError;

/// An object that is no step: what the storage engine counted for the table it is in.
const ENGINE_COUNTS: &str = "r_engine_stats";

pub(in crate::plan) fn parse(json: &str) -> Result<PlanNode, CoreError> {
    let mut document: Value = serde_json::from_str(json).map_err(|e| unreadable(&e.to_string()))?;
    let name = "query_block";
    match document.get_mut(name).map(Value::take) {
        Some(Value::Object(block)) => node(name.to_owned(), vec![block]),
        _ => Err(unreadable("there is no `query_block`")),
    }
}

/// The step `name`, with the properties of all of `parts`.
fn node(name: String, parts: Vec<Map<String, Value>>) -> Result<PlanNode, CoreError> {
    let mut node = PlanNode {
        node_type: name,
        ..PlanNode::default()
    };
    // MariaDB gives the time of all the loops together.
    let mut total_time = None;
    for (name, value) in parts.into_iter().flatten() {
        match name.as_str() {
            // How the table is reached, which MariaDB calls its join type.
            "access_type" => node.join_type = Some(text(value)),
            "table_name" => node.relation = Some(text(value)),
            "key" => node.index = Some(text(value)),
            "sort_key" => node.sort_keys = vec![text(value)],
            "rows" => node.estimated_rows = Some(number(&name, &value)?),
            "cost" => node.total_cost = Some(number(&name, &value)?),
            "r_rows" | "r_output_rows" => node.actual_rows = measured(&name, &value)?,
            "r_loops" => node.loops = measured(&name, &value)?,
            "r_total_time_ms" | "r_table_time_ms" => total_time = measured(&name, &value)?,
            ENGINE_COUNTS => node.extra.push((name, text(value))),
            _ => match steps(value) {
                Ok(parts) => node.children.push(self::node(name, parts)?),
                Err(value) => node.extra.push((name, text(value))),
            },
        }
    }
    // A write of one table has no loops: it runs once.
    node.actual_time = total_time.map(|time| time / node.loops.unwrap_or(1.0).max(1.0));
    Ok(node)
}

/// The objects `value` is made of, or `value` itself when it is a plain one.
fn steps(value: Value) -> Result<Vec<Map<String, Value>>, Value> {
    match value {
        Value::Object(step) => Ok(vec![step]),
        Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_object) => Ok(items
            .into_iter()
            .filter_map(|item| match item {
                Value::Object(step) => Some(step),
                _ => None,
            })
            .collect()),
        plain => Err(plain),
    }
}

#[cfg(test)]
mod tests;
