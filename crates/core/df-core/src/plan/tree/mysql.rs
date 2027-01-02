//! MySQL's plans, read from version 2 of its JSON output: the tree of steps its
//! `format=tree` prints. Version 1 nests query blocks and does not name the steps.

use df_driver_api::{Engine, ExecOutcome};
use df_sql::explain::{ExplainOptions, READ_MYSQL_JSON_VERSION, set_mysql_json_version};
use serde_json::Value;

use super::super::raw::{explain_sql, raw_plan};
use super::{PlanNode, json_options, list, measured, number, text, unreadable};
use crate::{CoreError, QueryTab};

const TREE_VERSION: u8 = 2;

/// What MySQL writes for a statement its plan tree does not cover, such as a `delete`
/// from one table.
const NO_PLAN: &str = "<not executable by iterator executor>";

pub(super) async fn plan(tab: &mut QueryTab, statement: &str) -> Result<PlanNode, CoreError> {
    // A statement that cannot be explained is refused before the session is touched.
    explain_sql(Engine::MySql, statement, json_options())?;
    let previous = json_version(tab).await?;
    parse(&json_plan(tab, statement, json_options(), previous).await?)
}

/// The plan as version 2 of the JSON. `previous` is the version the session is on, and is
/// left on.
pub(in crate::plan) async fn json_plan(
    tab: &mut QueryTab,
    statement: &str,
    options: ExplainOptions,
    previous: u8,
) -> Result<String, CoreError> {
    run(tab, &set_mysql_json_version(TREE_VERSION)).await?;
    let json = raw_plan(Engine::MySql, tab, statement, options).await;
    // The session gets its value back whether or not the explain worked.
    let restored = run(tab, &set_mysql_json_version(previous)).await;
    let json = json?;
    restored?;
    Ok(json)
}

async fn run(tab: &mut QueryTab, sql: &str) -> Result<ExecOutcome, CoreError> {
    tab.run_to_end(sql).await.outcome
}

/// The version the session is on. A server before MySQL 8.3 has none.
pub(in crate::plan) async fn json_version(tab: &mut QueryTab) -> Result<u8, CoreError> {
    let value = match run(tab, READ_MYSQL_JSON_VERSION).await? {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    };
    value
        .and_then(|version| version.parse().ok())
        .ok_or_else(|| unreadable("the session has no JSON format version"))
}

/// Reads the output of `explain format=json`, version 2: the root node itself.
pub(in crate::plan) fn parse(json: &str) -> Result<PlanNode, CoreError> {
    let document: Value = serde_json::from_str(json).map_err(|e| unreadable(&e.to_string()))?;
    let root = node(document)?;
    if root.node_type == NO_PLAN {
        return Err(unreadable("MySQL gives no plan tree for this statement"));
    }
    Ok(root)
}

/// MySQL leaves the figures out of some nodes, such as a sort without a limit or an
/// `insert`. It gives the cost of the first row on few nodes.
fn node(value: Value) -> Result<PlanNode, CoreError> {
    let Value::Object(properties) = value else {
        return Err(unreadable("a node is not an object"));
    };
    if !properties.contains_key("operation") {
        return Err(unreadable("a node has no `operation`"));
    }
    let mut node = PlanNode::default();
    // One pass over the properties keeps the extra ones in the server's order. The join
    // type stays among them: `operation` already says it.
    for (name, value) in properties {
        match name.as_str() {
            "operation" => node.node_type = text(value),
            "table_name" => node.relation = Some(text(value)),
            "index_name" => node.index = Some(text(value)),
            "alias" => node.alias = Some(text(value)),
            "sort_fields" => node.sort_keys = list(value)?.into_iter().map(text).collect(),
            "estimated_rows" => node.estimated_rows = Some(number(&name, &value)?),
            "estimated_first_row_cost" => node.startup_cost = Some(number(&name, &value)?),
            "estimated_total_cost" => node.total_cost = Some(number(&name, &value)?),
            "actual_rows" => node.actual_rows = measured(&name, &value)?,
            "actual_last_row_ms" => node.actual_time = measured(&name, &value)?,
            "actual_loops" => node.loops = measured(&name, &value)?,
            // Subqueries of the select list are listed apart from the other inputs.
            "inputs" | "inputs_from_select_list" => {
                for child in list(value)? {
                    node.children.push(self::node(child)?);
                }
            }
            _ => node.extra.push((name, text(value))),
        }
    }
    Ok(node)
}

#[cfg(test)]
mod tests;
