//! `complete`: what the editor offers with the caret at a place in a text.

use std::time::Instant;

use df_core::completion::{Suggestion, SuggestionKind, complete};
use df_core::{Explorer, ParamValues, TxMode};
use df_driver_api::Engine;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, open_query_tab, open_session, report_checks,
};
use crate::case::Case;
use crate::env::Env;

/// Completions timed for the latency limit.
const TIMED_CALLS: usize = 100;
const ACCEPTED_RUNS: &str = "accepting it yields a statement that runs";

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "caret"])?;
    let text = params.str("text")?;
    // A byte offset, or `end`.
    let caret = if matches!(params.opt_str("caret"), Ok(Some("end"))) {
        text.len()
    } else {
        usize::try_from(params.u64("caret")?)?
    };

    let engine = env.default_profile().config.engine;
    let mut explorer = Explorer::new(open_session(env, None).await?);
    // This first call loads the catalog; the timed ones find it cached.
    let suggestions = complete(engine, text, caret, None, &mut explorer).await?;
    let p95 = p95_ms(engine, text, caret, &mut explorer).await?;
    let mut sent = explorer.take_sent();

    let mut accepted = None;
    if case.expect.report.iter().any(|line| line == ACCEPTED_RUNS) {
        let (check, statements) = run_accepted(env, text, caret, suggestions.first()).await?;
        sent.extend(statements);
        accepted = Some(check);
    }

    let mut outcome = OpOutcome {
        sent,
        report: report_checks(case, |line| {
            if line == ACCEPTED_RUNS {
                accepted.take()
            } else {
                check_columns(line, &suggestions)
                    .or_else(|| check_first_join(line, suggestions.first()))
            }
        }),
        ..OpOutcome::default()
    };
    outcome.measured.insert("popup_p95_ms_max".into(), p95);
    Ok(outcome)
}

/// The 95th percentile of completion with cached metadata, without drawing anything.
async fn p95_ms(
    engine: Engine,
    text: &str,
    caret: usize,
    explorer: &mut Explorer,
) -> Result<f64, OpError> {
    let mut times = Vec::with_capacity(TIMED_CALLS);
    for _ in 0..TIMED_CALLS {
        let started = Instant::now();
        complete(engine, text, caret, None, explorer).await?;
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    Ok(times[TIMED_CALLS * 95 / 100 - 1])
}

/// Inserts the suggestion at the caret and runs the result, limited to a few rows.
async fn run_accepted(
    env: &Env,
    text: &str,
    caret: usize,
    first: Option<&Suggestion>,
) -> Result<(Check, Vec<String>), OpError> {
    let Some(first) = first else {
        return Ok((Check::new(false, "app suggests nothing"), Vec::new()));
    };
    let mut statement = text.to_owned();
    statement.insert_str(caret, &first.insert);
    statement.push_str(" limit 5");
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let result = tab.run_statement(&statement, &ParamValues::new()).await;
    let check = match result.outcome {
        Ok(_) => Check::new(true, statement),
        Err(err) => Check::new(false, format!("`{statement}` failed: {err}")),
    };
    Ok((check, tab.take_sent()))
}

fn check_columns(line: &str, suggestions: &[Suggestion]) -> Option<Check> {
    let expected: Vec<&str> = line
        .strip_prefix("suggestions are ")?
        .strip_suffix(" (table order), each with its type")?
        .split(", ")
        .collect();
    let names: Vec<&str> = suggestions.iter().map(|s| s.name.as_str()).collect();
    let offered: Vec<String> = suggestions
        .iter()
        .map(|s| match &s.kind {
            SuggestionKind::Column { type_name } => format!("{} {type_name}", s.name),
            _ => s.insert.clone(),
        })
        .collect();
    let typed = suggestions
        .iter()
        .all(|s| matches!(&s.kind, SuggestionKind::Column { type_name } if !type_name.is_empty()));
    Some(Check::new(
        names == expected && typed,
        format!("app suggests: {}", offered.join(", ")),
    ))
}

/// The line writes the alias the app chooses as `<alias>`.
fn check_first_join(line: &str, first: Option<&Suggestion>) -> Option<Check> {
    let (table, condition) = line
        .strip_prefix("the first suggestion joins ")?
        .split_once(" on ")?;
    let insert = first.map_or("", |s| s.insert.as_str());
    let alias = insert
        .strip_prefix(table)
        .and_then(|rest| rest.trim_start().split_once(" on "))
        .map(|(alias, _)| alias);
    let ok = alias.is_some_and(|alias| {
        insert == format!("{table} {alias} on {}", condition.replace("<alias>", alias))
    });
    Some(Check::new(ok, format!("app suggests first: {insert}")))
}
