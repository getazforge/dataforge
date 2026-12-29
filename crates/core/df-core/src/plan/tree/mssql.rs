//! SQL Server's estimated plan, read from its showplan XML: a statement over a tree of
//! `RelOp` operators.

use df_driver_api::{DriverError, Engine, ErrorKind, ExecOutcome};
use df_sql::Dialect;
use df_sql::explain::{SET_MSSQL_SHOWPLAN_OFF, SET_MSSQL_SHOWPLAN_ON};
use roxmltree::{Document, Node};

use super::{PlanNode, unreadable};
use crate::query::{TxEffect, effect_of};
use crate::{CoreError, QueryTab};

pub(super) async fn plan(tab: &mut QueryTab, statement: &str) -> Result<PlanNode, CoreError> {
    check(statement)?;
    let xml = match run(tab, SET_MSSQL_SHOWPLAN_ON).await {
        Ok(_) => run(tab, statement).await,
        Err(e) => Err(e),
    };
    // Off again whether or not there is a plan: the session would run nothing otherwise.
    let restored = run(tab, SET_MSSQL_SHOWPLAN_OFF).await;
    // Asked about a failure while showplan was on, the server only answered with a plan.
    let xml = match xml {
        Err(CoreError::Driver(err))
            if tab.tx_state().is_open() && tab.ask_after_failure().await =>
        {
            Err(CoreError::RolledBackByServer(err.into()))
        }
        xml => xml,
    };
    let xml = xml?;
    restored?;
    parse(&text(xml)?)
}

/// Refuses what cannot be explained before anything is sent.
fn check(statement: &str) -> Result<(), CoreError> {
    let refused = |reason| {
        Err(CoreError::Driver(DriverError::new(
            ErrorKind::Unsupported,
            reason,
        )))
    };
    match df_sql::split_as(Dialect::SqlServer, statement).as_slice() {
        // Sent to be explained it neither opens nor ends one, but the tab would believe
        // it did.
        [one] if effect_of(Engine::SqlServer, one) != TxEffect::None => {
            refused("explain does not take a statement that begins or ends a transaction")
        }
        [] | [_] => Ok(()),
        _ => refused("explain takes one statement: select only one"),
    }
}

async fn run(tab: &mut QueryTab, sql: &str) -> Result<ExecOutcome, CoreError> {
    tab.run_to_end(sql).await.outcome
}

/// The XML document, which is the one value returned.
fn text(outcome: ExecOutcome) -> Result<String, CoreError> {
    match outcome {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    }
    .ok_or_else(|| unreadable("SQL Server returned no plan"))
}

/// The root is the statement, over the operators that carry it out; one the server has
/// nothing to work out for, such as `use`, is a root alone.
fn parse(xml: &str) -> Result<PlanNode, CoreError> {
    let document = Document::parse(xml).map_err(|e| unreadable(&e.to_string()))?;
    let statements: Vec<Node> = document
        .descendants()
        .filter(|node| is(node, "Statements"))
        .flat_map(|list| list.children().filter(Node::is_element))
        .collect();
    let [statement] = statements.as_slice() else {
        return Err(unreadable(&format!(
            "it holds {} statements, not one",
            statements.len()
        )));
    };
    // A condition or a cursor nests statements of their own, which are not read yet.
    if !is(statement, "StmtSimple") {
        return Err(unreadable(
            "only the plan of a simple statement can be shown",
        ));
    }
    let mut root = PlanNode {
        node_type: "Statement".to_owned(),
        ..PlanNode::default()
    };
    for attribute in statement.attributes() {
        let value = attribute.value();
        match attribute.name() {
            "StatementType" => root.node_type = value.to_owned(),
            "StatementEstRows" => root.estimated_rows = Some(number(attribute.name(), value)?),
            "StatementSubTreeCost" => root.total_cost = Some(number(attribute.name(), value)?),
            name => root.extra.push((name.to_owned(), value.to_owned())),
        }
    }
    let mut parts = Parts::default();
    parts.collect(*statement);
    root.children = parts.operators()?;
    Ok(root)
}

/// What an element holds down to the next operators, which keep their own.
#[derive(Default)]
struct Parts<'a, 'input> {
    operators: Vec<Node<'a, 'input>>,
    /// The first object named: a write lists the table before its other indexes.
    object: Option<Node<'a, 'input>>,
    order_by: Option<Node<'a, 'input>>,
}

impl<'a, 'input> Parts<'a, 'input> {
    fn collect(&mut self, element: Node<'a, 'input>) {
        for child in element.children().filter(Node::is_element) {
            match child.tag_name().name() {
                "RelOp" => {
                    self.operators.push(child);
                    continue;
                }
                "Object" => {
                    self.object.get_or_insert(child);
                }
                "OrderBy" => {
                    self.order_by.get_or_insert(child);
                }
                _ => {}
            }
            self.collect(child);
        }
    }

    fn operators(&self) -> Result<Vec<PlanNode>, CoreError> {
        self.operators.iter().map(|&o| operator(o)).collect()
    }
}

/// A `RelOp`. It has one cost, of its whole subtree, and none for the first row.
fn operator(element: Node) -> Result<PlanNode, CoreError> {
    let mut node = PlanNode::default();
    for attribute in element.attributes() {
        let value = attribute.value();
        match attribute.name() {
            "PhysicalOp" => node.node_type = value.to_owned(),
            "EstimateRows" => node.estimated_rows = Some(number(attribute.name(), value)?),
            "EstimatedTotalSubtreeCost" => node.total_cost = Some(number(attribute.name(), value)?),
            name => node.extra.push((name.to_owned(), value.to_owned())),
        }
    }
    if node.node_type.is_empty() {
        return Err(unreadable("an operator has no `PhysicalOp`"));
    }
    let mut parts = Parts::default();
    parts.collect(element);
    if let Some(object) = parts.object {
        read_object(&mut node, object);
    }
    if let Some(order_by) = parts.order_by {
        node.sort_keys = sort_keys(order_by);
    }
    node.children = parts.operators()?;
    Ok(node)
}

fn read_object(node: &mut PlanNode, object: Node) {
    for attribute in object.attributes() {
        let value = unquoted(attribute.value());
        match attribute.name() {
            "Table" => node.relation = Some(value),
            "Index" => node.index = Some(value),
            "Alias" => node.alias = Some(value),
            name => node.extra.push((name.to_owned(), value)),
        }
    }
}

fn sort_keys(order_by: Node) -> Vec<String> {
    order_by
        .children()
        .filter(|column| is(column, "OrderByColumn"))
        .filter_map(|column| {
            let name = column
                .children()
                .find_map(|reference| reference.attribute("Column"))?;
            Some(match column.attribute("Ascending") {
                Some("0" | "false") => format!("{name} DESC"),
                _ => name.to_owned(),
            })
        })
        .collect()
}

/// `[a]]b]` is the name `a]b`.
fn unquoted(name: &str) -> String {
    name.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map_or_else(|| name.to_owned(), |inner| inner.replace("]]", "]"))
}

fn number(name: &str, value: &str) -> Result<f64, CoreError> {
    value
        .parse()
        .map_err(|_| unreadable(&format!("`{name}` is not a number")))
}

/// Whether `node` is an element of that name, whatever its namespace.
fn is(node: &Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

#[cfg(test)]
mod tests;
