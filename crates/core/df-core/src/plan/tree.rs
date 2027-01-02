//! The plan as a tree of nodes, read from the server's JSON or XML output.

pub(super) mod mariadb;
mod mssql;
pub(super) mod mysql;
pub(super) mod postgres;

use df_driver_api::Engine;
use df_sql::explain::{ExplainFormat, ExplainOptions};
use postgres::parse;
use serde_json::Value;

use super::raw_plan;
use crate::{CoreError, QueryTab};

/// One step of a plan. Names and figures are the server's own; a figure the server did
/// not send is `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanNode {
    /// What the node does, such as `Seq Scan` or `Nested loop inner join`.
    pub node_type: String,
    pub join_type: Option<String>,
    pub relation: Option<String>,
    pub index: Option<String>,
    pub alias: Option<String>,
    pub sort_keys: Vec<String>,
    pub estimated_rows: Option<f64>,
    /// The cost of the first row, which SQL Server never gives and MySQL seldom does.
    pub startup_cost: Option<f64>,
    pub total_cost: Option<f64>,
    /// The rows the step really returned each time it ran. This figure and the next two are
    /// there only when the statement was run for its plan.
    pub actual_rows: Option<f64>,
    /// The milliseconds the step took each time it ran.
    pub actual_time: Option<f64>,
    /// How many times the step ran.
    pub loops: Option<f64>,
    /// Everything else the server said about the node, in its order: name and value,
    /// where a value that is not a string is written as JSON.
    pub extra: Vec<(String, String)>,
    pub children: Vec<PlanNode>,
}

/// The estimated plan of `statement`, which is not executed. `engine` is the one `tab`
/// is connected to; only PostgreSQL's, MySQL's and SQL Server's plans can be read so far,
/// and any other engine is refused before anything is sent.
///
/// MySQL writes the tree only with a variable of the session set, and SQL Server gives a
/// plan only while the session is told not to run statements. Either setting is made for
/// the explain and then put back.
pub async fn plan_tree(
    engine: Engine,
    tab: &mut QueryTab,
    statement: &str,
) -> Result<PlanNode, CoreError> {
    match engine {
        Engine::Postgres => parse(&raw_plan(engine, tab, statement, json_options()).await?),
        Engine::MySql => mysql::plan(tab, statement).await,
        Engine::SqlServer => mssql::plan(tab, statement).await,
        Engine::MariaDb | Engine::Sqlite | Engine::MongoDb | Engine::Redis => {
            Err(CoreError::UnsupportedPlanTree(engine))
        }
    }
}

/// Costs stay on: they carry the figures of the nodes.
fn json_options() -> ExplainOptions {
    ExplainOptions {
        format: ExplainFormat::Json,
        ..ExplainOptions::default()
    }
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

/// A figure of a run, which is `null` for a step that never ran.
fn measured(name: &str, value: &Value) -> Result<Option<f64>, CoreError> {
    match value {
        Value::Null => Ok(None),
        value => number(name, value).map(Some),
    }
}

fn unreadable(reason: &str) -> CoreError {
    CoreError::UnexpectedResult(format!("the plan could not be read: {reason}"))
}

#[cfg(test)]
mod tests;
