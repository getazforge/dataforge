//! The plan as a tree of nodes, read from PostgreSQL's JSON output.

use df_driver_api::Engine;
use df_sql::explain::{ExplainFormat, ExplainOptions};
use serde_json::{Map, Value};

use super::raw_plan;
use crate::{CoreError, QueryTab};

/// One step of a plan. Names and figures are the server's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanNode {
    /// What the node does, such as `Seq Scan` or `Hash Join`.
    pub node_type: String,
    pub join_type: Option<String>,
    pub relation: Option<String>,
    pub index: Option<String>,
    pub alias: Option<String>,
    pub sort_keys: Vec<String>,
    pub estimated_rows: f64,
    pub startup_cost: f64,
    pub total_cost: f64,
    /// Everything else the server said about the node, in its order: name and value,
    /// where a value that is not a string is written as JSON.
    pub extra: Vec<(String, String)>,
    pub children: Vec<PlanNode>,
}

/// The estimated plan of `statement`, which is not executed. `engine` is the one `tab`
/// is connected to; only PostgreSQL's plans can be read so far, and any other engine is
/// refused before anything is sent.
pub async fn plan_tree(
    engine: Engine,
    tab: &mut QueryTab,
    statement: &str,
) -> Result<PlanNode, CoreError> {
    if engine != Engine::Postgres {
        return Err(CoreError::UnsupportedPlanTree(engine));
    }
    // Costs stay on: they carry the figures every node has.
    let options = ExplainOptions {
        format: ExplainFormat::Json,
        ..ExplainOptions::default()
    };
    parse(&raw_plan(engine, tab, statement, options).await?)
}

/// Reads the output of `explain (format json)`: a list holding one plan.
fn parse(json: &str) -> Result<PlanNode, CoreError> {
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
            "Plan Rows" => node.estimated_rows = number(&name, &value)?,
            "Startup Cost" => node.startup_cost = number(&name, &value)?,
            "Total Cost" => node.total_cost = number(&name, &value)?,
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

fn text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

fn list(value: Value) -> Result<Vec<Value>, CoreError> {
    match value {
        Value::Array(items) => Ok(items),
        other => Err(unreadable(&format!("`{other}` is not a list"))),
    }
}

fn number(name: &str, value: &Value) -> Result<f64, CoreError> {
    value
        .as_f64()
        .ok_or_else(|| unreadable(&format!("`{name}` is not a number")))
}

fn unreadable(reason: &str) -> CoreError {
    CoreError::UnexpectedResult(format!("the plan could not be read: {reason}"))
}

#[cfg(test)]
mod tests;
