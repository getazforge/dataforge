//! The operator tree, checked against the XML the native client gets from SQL Server.

use anyhow::Context as _;
use df_core::TxMode;
use df_core::plan::{PlanNode, plan_tree};
use df_driver_api::{Engine, ExecOutcome};
use roxmltree::{Document, Node};

use super::super::{Check, OpError, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

/// What a node must say of its operator: operation, estimated rows, total cost, and
/// the table and index it reads.
type Operator = (
    String,
    Option<f64>,
    Option<f64>,
    Option<String>,
    Option<String>,
);

pub(super) async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "analyze"])?;
    if params.bool("analyze", false)? {
        return Err(OpError::Pending(
            "the actual plan is not implemented yet".to_owned(),
        ));
    }
    let engine = env.default_profile().config.engine;
    if engine != Engine::SqlServer {
        return Err(OpError::Pending(
            "the plan tree is checked only on SQL Server so far".to_owned(),
        ));
    }
    let statement = params.str("statement")?;

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let plan = plan_tree(engine, &mut tab, statement).await;
    let sent = tab.take_sent();
    // The same session, after the explain: it must run statements again.
    let after = tab.run_statement("select 1", &Default::default()).await;
    let runs_again = matches!(
        after.outcome,
        Ok(ExecOutcome::Rows(set)) if set.rows == [[Some("1".to_owned())]]
    );
    let mut outcome = OpOutcome {
        error: plan.as_ref().err().map(ToString::to_string),
        sent: sent.clone(),
        ..OpOutcome::default()
    };

    let server = server_operators(env, statement).await?;
    let plan = plan.ok();
    outcome.report = report_checks(case, |line| match line {
        "a tree whose root is the select and that contains a sort (TopN) node" => {
            Some(select_over_top_n(plan.as_ref()))
        }
        "each node has operation, estimated rows and total cost; object and index names where the node reads one" => {
            Some(same_operators(plan.as_ref(), &server))
        }
        "the statement itself is not executed" => Some(only_planned(&sent, statement, runs_again)),
        _ => None,
    });
    Ok(outcome)
}

/// The operators of the server's own XML, in document order.
async fn server_operators(env: &Env, statement: &str) -> Result<Vec<Operator>, OpError> {
    env.native.batch("set showplan_xml on").await?;
    let rows = env.native.rows(statement).await;
    env.native.batch("set showplan_xml off").await?;
    let xml = rows?
        .into_iter()
        .flatten()
        .next()
        .flatten()
        .context("SQL Server returned no plan")?;
    let document = Document::parse(&xml)?;
    elements(document.root(), "RelOp")
        .map(|operator| {
            let number = |name| -> anyhow::Result<f64> {
                Ok(operator
                    .attribute(name)
                    .with_context(|| format!("an operator has no {name}"))?
                    .parse()?)
            };
            // The object of this operator, not of one under it.
            let object = elements(operator, "Object").find(|object| {
                object.ancestors().find(|a| a.tag_name().name() == "RelOp") == Some(operator)
            });
            let named = |name| {
                let value = object?.attribute(name)?;
                Some(value.trim_matches(['[', ']']).to_owned())
            };
            Ok((
                operator
                    .attribute("PhysicalOp")
                    .unwrap_or_default()
                    .to_owned(),
                Some(number("EstimateRows")?),
                Some(number("EstimatedTotalSubtreeCost")?),
                named("Table"),
                named("Index"),
            ))
        })
        .collect::<anyhow::Result<_>>()
        .map_err(OpError::Failed)
}

fn elements<'a, 'input>(
    under: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    under
        .descendants()
        .filter(move |node| node.tag_name().name() == name)
}

/// The node and all under it, each before its children.
fn nodes(node: &PlanNode) -> Vec<&PlanNode> {
    let below = node.children.iter().flat_map(nodes);
    std::iter::once(node).chain(below).collect()
}

fn select_over_top_n(plan: Option<&PlanNode>) -> Check {
    let Some(root) = plan else {
        return Check::new(false, "no tree");
    };
    let top_n = nodes(root).into_iter().any(|node| {
        node.node_type.contains("Sort")
            && node
                .extra
                .iter()
                .any(|(name, value)| name == "LogicalOp" && value.contains("TopN"))
    });
    Check::new(
        root.node_type == "SELECT" && top_n,
        format!("root `{}`, TopN sort: {top_n}", root.node_type),
    )
}

/// Every node under the statement says what its operator in the server's XML says.
fn same_operators(plan: Option<&PlanNode>, server: &[Operator]) -> Check {
    let shown: Vec<Operator> = plan
        .into_iter()
        .flat_map(|root| nodes(root).into_iter().skip(1))
        .map(|node| {
            (
                node.node_type.clone(),
                node.estimated_rows,
                node.total_cost,
                node.relation.clone(),
                node.index.clone(),
            )
        })
        .collect();
    Check::new(
        !server.is_empty() && shown == server,
        format!("app shows: {shown:?}; server's XML: {server:?}"),
    )
}

/// The statement went to the server only while it was told not to run anything.
fn only_planned(sent: &[String], statement: &str, runs_again: bool) -> Check {
    let at = |wanted: &str| sent.iter().position(|sql| sql == wanted);
    let order = match (
        at("set showplan_xml on"),
        at(statement),
        at("set showplan_xml off"),
    ) {
        (Some(on), Some(run), Some(off)) => on < run && run < off,
        _ => false,
    };
    Check::new(
        order && runs_again,
        format!("sent: {sent:?}; the session runs statements again: {runs_again}"),
    )
}
