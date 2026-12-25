//! `local_history`: record a console's edits as revisions, list them, diff one against
//! the current text and revert to it, reading the project file back with a new store at
//! each step, as the next start of the app would.

use std::time::SystemTime;

use anyhow::{Context, anyhow};
use df_core::{DiffLine, LocalHistory, Revision, WorkspaceStore};
use df_sql::refactor::rename_cte;

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

const PROJECT: &str = "conformance";
const CONSOLE: &str = "console";
/// A second console, for the revision a refactoring produces: the case's edits are all
/// typing.
const REFACTORED: &str = "console_2";
const STATEMENT: &str = "with a as (select 1) select * from a";
const REFACTORING: &str = "Rename common table expression";

pub fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["edits", "revert_to"])?;
    let edits = params.strings("edits")?;
    let revert_to = usize::try_from(params.u64("revert_to")?)?;
    let current = *edits
        .last()
        .ok_or_else(|| OpError::Failed(anyhow!("`edits` is empty")))?;

    let folder = env
        .work_dir
        .join(format!("local-history-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    let store = || WorkspaceStore::new(&folder);
    let load = |console| store().load_local_history(PROJECT, console);

    let before = SystemTime::now();
    let mut history = LocalHistory::default();
    for text in &edits {
        history.record(revision(text, None));
    }
    store().save_local_history(PROJECT, CONSOLE, &history)?;
    let mut refactored = LocalHistory::default();
    refactored.record(revision(STATEMENT, None));
    let renamed = rename_cte(STATEMENT, "a", "b")?;
    refactored.record(revision(&renamed, Some(REFACTORING)));
    store().save_local_history(PROJECT, REFACTORED, &refactored)?;
    let after = SystemTime::now();

    let listed = load(CONSOLE)?;
    let labelled = load(REFACTORED)?;

    let compared = load(CONSOLE)?;
    let diff = compared
        .diff(revert_to, current)
        .with_context(|| format!("there is no revision {revert_to}"))?;

    let mut reverting = load(CONSOLE)?;
    let console = reverting
        .revert_text(revert_to)
        .with_context(|| format!("there is no revision {revert_to}"))?
        .to_owned();
    reverting.record(revision(&console, None));
    store().save_local_history(PROJECT, CONSOLE, &reverting)?;
    let reverted = load(CONSOLE)?;
    std::fs::remove_dir_all(&folder)?;

    let report = report_checks(case, |line| match line {
        "two revisions are listed with timestamps; refactorings are labelled by name" => {
            let revisions = listed.revisions();
            let typed = revisions
                .iter()
                .map(|r| r.text.as_str())
                .eq(edits.iter().copied())
                && revisions.iter().all(|r| r.label.is_none());
            let timed = revisions.is_sorted_by_key(|r| r.recorded_at)
                && revisions
                    .iter()
                    .all(|r| (before..=after).contains(&r.recorded_at));
            let named = matches!(
                labelled.revisions(),
                [_, last] if last.text == renamed && last.label.as_deref() == Some(REFACTORING)
            );
            Some(Check::new(
                revisions.len() == 2 && typed && timed && named,
                format!(
                    "listed: {revisions:?}; refactored: {:?}",
                    labelled.revisions()
                ),
            ))
        }
        "the diff of revision 0 against current shows one added line" => {
            let added = diff
                .iter()
                .filter(|l| matches!(l, DiffLine::Added(_)))
                .count();
            let removed = diff.iter().any(|l| matches!(l, DiffLine::Removed(_)));
            Some(Check::new(
                revert_to == 0 && added == 1 && !removed,
                format!("diff: {diff:?}"),
            ))
        }
        "after revert the console text is `select 1;`" => Some(Check::new(
            console == "select 1;"
                && reverted.revisions().last().map(|r| r.text.as_str()) == Some("select 1;"),
            format!("console: {console:?}; saved: {:?}", reverted.revisions()),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

fn revision(text: &str, label: Option<&str>) -> Revision {
    Revision {
        text: text.to_owned(),
        recorded_at: SystemTime::now(),
        label: label.map(str::to_owned),
    }
}
