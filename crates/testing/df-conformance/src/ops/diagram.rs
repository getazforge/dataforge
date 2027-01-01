//! `diagram_*`: work on a schema diagram, which is a view over the catalog.

use anyhow::anyhow;
use df_core::diagram::Described;
use df_core::{
    ConfirmAnswer, Diagram, DiagramCloseOutcome, DiscardAnswer, Explorer, Loss, NodeAction,
    Position, TableChange, TxMode,
};
use df_driver_api::{ColumnInfo, Engine, ForeignKey, TableDetails};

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
            .confirmation(Engine::Postgres)?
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

/// A diagram of two tables and one foreign key, built without a database.
fn synthetic_diagram() -> Diagram {
    let column = |name: &str| ColumnInfo {
        name: name.to_owned(),
        type_name: "integer".to_owned(),
        nullable: false,
        enum_labels: Vec::new(),
    };
    let parent = TableDetails {
        columns: vec![column("id")],
        ..TableDetails::default()
    };
    let child = TableDetails {
        columns: vec![column("id"), column("a_id")],
        foreign_keys: vec![ForeignKey {
            name: "b_a_id_fkey".to_owned(),
            columns: vec!["a_id".to_owned()],
            referenced_schema: "s".to_owned(),
            referenced_table: "a".to_owned(),
            referenced_columns: vec!["id".to_owned()],
        }],
        ..TableDetails::default()
    };
    let tables = vec![Described::table("a", parent), Described::table("b", child)];
    Diagram::from_tables("s", tables)
}

/// Makes one of the case's `changes` and returns what closing should then say is at stake.
fn change_layout(diagram: &mut Diagram, change: &str) -> Result<Loss, OpError> {
    let below = Position { column: 0, row: 1 };
    match change {
        "move_node" if diagram.move_node("b", below) => Ok(Loss::MovedNode("b".to_owned())),
        "add_note" => {
            diagram.add_note("a note", below);
            Ok(Loss::Note("a note".to_owned()))
        }
        other => Err(OpError::Failed(anyhow!("cannot make the change `{other}`"))),
    }
}

/// `diagram_close`: change the layout, then close the diagram. Nothing is saved, so the
/// app has to ask.
pub fn close(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["changes"])?;
    let untouched = synthetic_diagram().close(None);
    let mut diagram = synthetic_diagram();
    let mut made = Vec::new();
    for change in params.strings("changes")? {
        made.push(change_layout(&mut diagram, change)?);
    }

    let asked = diagram.close(None);
    let cancelled = diagram.close(Some(DiscardAnswer::Cancel));
    let kept = diagram.close(None) == asked;
    let discarded = diagram.close(Some(DiscardAnswer::Discard));

    let report = report_checks(case, |line| match line {
        "reopening the diagram shows the moved node and the note, or closing asked whether to \
         save" => Some(Check::new(
            untouched == DiagramCloseOutcome::Closed
                && matches!(
                    &asked,
                    DiagramCloseOutcome::NeedsAnswer(prompt)
                        if made.iter().all(|loss| prompt.lost.contains(loss))
                            && prompt.lost.len() == made.len()
                )
                && cancelled == DiagramCloseOutcome::StayedOpen
                && kept
                && discarded == DiagramCloseOutcome::Closed,
            format!(
                "unchanged: {untouched:?}; after the changes: {asked:?}; cancel: {cancelled:?}, \
                 changes kept: {kept}; discard: {discarded:?}"
            ),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}
