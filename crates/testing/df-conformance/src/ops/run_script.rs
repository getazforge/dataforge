//! `run_script`: run a script in one query tab, then commit or roll back.

use df_core::ScriptRun;
use df_driver_api::ExecOutcome;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, probe_state,
    report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "tx_mode",
        "statements",
        "script",
        "on_error",
        "transaction",
        "then",
    ])?;
    let script = match params.opt_str("script")? {
        Some(script) => script.to_owned(),
        None => params.strings("statements")?.join(";\n"),
    };
    let mut tab = open_query_tab(env, params.tx_mode()?, false).await?;
    let run = tab.run_script(&script, params.script_mode()?).await;

    // What another session sees before and after `then` ends the transaction.
    let (mut before, mut after) = (None, None);
    if let Some(then) = params.opt_str("then")? {
        before = probe_state(env, case).await?.map(|p| p.seen);
        match then {
            "commit" => tab.commit().await?,
            "rollback" => tab.rollback().await?,
            other => {
                return Err(OpError::Pending(format!(
                    "`then: {other}` is not implemented yet"
                )));
            }
        }
        after = probe_state(env, case).await?.map(|p| p.seen);
    }

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: first_error(&run),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| {
        if let Some(rest) = line.strip_prefix("before Commit a second session counts ") {
            let (expected_before, expected_after) =
                rest.split_once(" rows; after Commit it counts ")?;
            return Some(Check::new(
                before.as_deref() == Some(expected_before)
                    && after.as_deref() == Some(expected_after),
                format!("second session counted {before:?} before Commit and {after:?} after"),
            ));
        }
        if let Some(summary) =
            line.strip_suffix(" (statements are split by the client, not sent as one batch)")
        {
            return Some(split_by_client(&run, &outcome.sent, summary));
        }
        check_output(&run, &script, line)
    });
    Ok(outcome)
}

/// The summary is `expected`, and the server got each statement on its own.
fn split_by_client(run: &ScriptRun, sent: &[String], expected: &str) -> Check {
    let summary = run.summary();
    // In order, though a driver may send queries of its own in between.
    let mut messages = sent.iter();
    let one_by_one = run.statements.len() > 1
        && run
            .statements
            .iter()
            .all(|r| messages.any(|message| *message == r.sql));
    Check::new(
        one_by_one && summary.iter().any(|l| l == expected),
        format!("app reports: {summary:?}; sent: {sent:?}"),
    )
}

/// Checks a report line against the run's summary and output entries.
fn check_output(run: &ScriptRun, script: &str, line: &str) -> Option<Check> {
    if is_summary_line(line) {
        let summary = run.summary();
        return Some(Check::new(
            summary.iter().any(|l| l == line),
            format!("app reports: {summary:?}"),
        ));
    }
    if let Some(rest) = line.strip_prefix("statement ") {
        let number: usize = rest
            .strip_suffix(" carries the server error and its position in the file")?
            .parse()
            .ok()?;
        return Some(error_entry(run, script, number));
    }
    if line == "rows affected are reported per statement" {
        return Some(rows_affected(run));
    }
    if let Some(rest) = line.strip_prefix("the text `") {
        let text = rest.strip_suffix("` appears in the output")?;
        let notices: Vec<&String> = run.statements.iter().flat_map(|r| &r.notices).collect();
        return Some(Check::new(
            notices.iter().any(|n| n.contains(text)),
            format!("notices in the output: {notices:?}"),
        ));
    }
    if line.contains(" entries with durations; ") {
        let actual = entries_and_grids(run);
        return Some(Check::new(line == actual, format!("app reports: {actual}")));
    }
    None
}

fn is_summary_line(line: &str) -> bool {
    let counts = line
        .split_once(' ')
        .is_some_and(|(n, rest)| n.parse::<usize>().is_ok() && rest.starts_with("statement"));
    counts || line.starts_with("rolled back: ") || line.starts_with("committed: ")
}

/// The entry carries the server's error code, and its line is where the statement
/// starts in the script.
fn error_entry(run: &ScriptRun, script: &str, number: usize) -> Check {
    let Some(entry) = number.checked_sub(1).and_then(|i| run.statements.get(i)) else {
        return Check::new(false, format!("the run has no statement {number}"));
    };
    let code = entry
        .outcome
        .as_ref()
        .err()
        .and_then(|err| err.driver_error())
        .and_then(|err| err.code.clone());
    let start = script.find(entry.sql.as_str());
    let line = start.map(|offset| script[..offset].matches('\n').count() + 1);
    Check::new(
        code.is_some() && line == Some(entry.line) && start == Some(entry.span.start),
        format!(
            "statement {number}: error code {code:?}, reported at line {} (byte {}), found at line {line:?}",
            entry.line, entry.span.start
        ),
    )
}

/// Every statement that succeeded reports the rows it changed; each one of the script
/// inserts a single row.
fn rows_affected(run: &ScriptRun) -> Check {
    let reported: Vec<Option<u64>> = run
        .statements
        .iter()
        .filter_map(|r| r.outcome.as_ref().ok())
        .map(|outcome| match outcome {
            ExecOutcome::Command { rows_affected } => Some(*rows_affected),
            ExecOutcome::Rows(_) => None,
        })
        .collect();
    Check::new(
        !reported.is_empty() && reported.iter().all(|r| *r == Some(1)),
        format!("rows affected per successful statement: {reported:?}"),
    )
}

/// `three entries with durations; two result grids (a = 1, b = 2)`, from the run.
fn entries_and_grids(run: &ScriptRun) -> String {
    let timed = run
        .statements
        .iter()
        .filter(|r| !r.elapsed.is_zero())
        .count();
    let grids: Vec<String> = run
        .statements
        .iter()
        .filter_map(|r| match &r.outcome {
            Ok(ExecOutcome::Rows(set)) => Some(set),
            _ => None,
        })
        .map(|set| {
            let name = set.columns.first().map_or("", |c| c.name.as_str());
            let value = set
                .rows
                .first()
                .and_then(|row| row.first().cloned().flatten());
            format!("{name} = {}", value.unwrap_or_default())
        })
        .collect();
    format!(
        "{} entries with durations; {} result grids ({})",
        number_word(timed),
        number_word(grids.len()),
        grids.join(", ")
    )
}

fn number_word(n: usize) -> String {
    const WORDS: [&str; 6] = ["zero", "one", "two", "three", "four", "five"];
    WORDS
        .get(n)
        .map_or_else(|| n.to_string(), |w| (*w).to_owned())
}
