//! `diagram_*`: work on a schema diagram, which is a view over the catalog.

use anyhow::anyhow;
use df_core::{ConfirmAnswer, Diagram, Explorer, NodeAction, TableChange, TxMode};

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session,
    report_checks, split_table,
};
use crate::case::Case;
use crate::env::Env;

/// The diagram of `schema`, with the statements that loaded it already set aside.
async fn open_diagram(env: &Env, schema: &str) -> Result<(Explorer, Diagram), OpError> {
    let mut explorer = Explorer::new(open_session(env, None).await?);
    let diagram = Diagram::load(&mut explorer, schema).await?;
    explorer.take_sent();
    Ok((explorer, diagram))
}

/// `diagram_remove_node`: take a table out of the diagram.
pub async fn remove_node(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["schema", "node"])?;
    let node = params.str("node")?;
    let (mut explorer, mut diagram) = open_diagram(env, params.str("schema")?).await?;
    if !diagram.nodes().iter().any(|n| n.table == node) {
        return Err(OpError::Failed(anyhow!("the diagram has no node `{node}`")));
    }
    let edges_before = diagram.edges().len();

    let command = NodeAction::RemoveFromDiagram.label();
    diagram.remove(node);
    let sent = explorer.take_sent();

    let left: Vec<&str> = diagram.nodes().iter().map(|n| n.table.as_str()).collect();
    let report = report_checks(case, |line| match line {
        "the diagram shows only table a; the command is labelled as removing from the diagram, \
         not as drop" => Some(Check::new(
            left == ["a"]
                && edges_before == 1
                && diagram.edges().is_empty()
                && command == "Remove from diagram"
                && sent.is_empty(),
            format!(
                "nodes: {left:?}; edges: {edges_before} before, now {:?}; command: \
                 {command:?}; sent: {sent:?}",
                diagram.edges()
            ),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        sent,
        report,
        ..OpOutcome::default()
    })
}

/// `diagram_new_column`: "New column…" on a node, then apply (`confirm: true`) or cancel.
pub async fn new_column(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "confirm"])?;
    let (schema, table) = split_table(params.str("table")?)?;
    let (mut explorer, diagram) = open_diagram(env, schema).await?;
    let columns = diagram
        .nodes()
        .iter()
        .find(|n| n.table == table)
        .map(|n| n.columns.len());
    let edit = diagram
        .new_column(table)
        .ok_or_else(|| OpError::Failed(anyhow!("the diagram has no node `{table}`")))?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;

    let opened = (edit.schema(), edit.table()) == (schema, table);
    let pending = edit.changes().to_vec();
    let mut outcome = OpOutcome::default();
    let mut prompt = None;
    if params.bool("confirm", true)? {
        let run = edit
            .confirmation()
            .answer(ConfirmAnswer::Run, &mut tab)
            .await;
        outcome.error = run.as_ref().and_then(first_error);
    } else {
        // The question comes first: the change is still there while it is asked.
        let asked = edit.cancel();
        prompt = Some((asked, edit.changes() == pending));
    }
    outcome.sent = [explorer.take_sent(), tab.take_sent()].concat();

    outcome.report = report_checks(case, |line| match line {
        "the table editor opens with one new column pending" => Some(Check::new(
            opened && matches!(pending.as_slice(), [TableChange::AddColumn(_)]),
            format!(
                "editor on {schema}.{table} ({columns:?} columns): {opened}; pending: {pending:?}"
            ),
        )),
        "cancelling asks before discarding" => Some(Check::new(
            prompt
                .as_ref()
                .is_some_and(|(asked, kept)| asked.question == "Discard pending changes?" && *kept)
                && outcome.sent.is_empty(),
            format!(
                "prompt and changes kept: {prompt:?}; sent: {:?}",
                outcome.sent
            ),
        )),
        _ => None,
    });
    Ok(outcome)
}
