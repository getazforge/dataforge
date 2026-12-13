//! `run_statement`: run one statement in a query tab, with bound parameters or on a
//! read-only connection.

use df_core::{CoreError, ParamValues, StatementResult, TxMode};
use df_driver_api::ExecOutcome;

use super::{Check, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "parameters", "read_only"])?;
    let values = params.values("parameters")?;
    let mut tab = open_query_tab(env, TxMode::Auto, params.bool("read_only", false)?).await?;
    let result = tab.run_statement(params.str("statement")?, &values).await;
    let sent = tab.take_sent();

    let mut outcome = OpOutcome {
        error: result.outcome.as_ref().err().map(ToString::to_string),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| match line {
        "the statement text sent to the server contains a placeholder, not the literal" => {
            Some(bound_not_spliced(&sent, &values))
        }
        "the statement is classified as a write and blocked with a message naming the read-only option" => {
            Some(blocked_as_write(&result, &sent))
        }
        "zero rows" => Some(row_values(&result, &[])),
        _ => {
            let value = line.strip_prefix("one row: ")?;
            Some(row_values(&result, &[value]))
        }
    });
    outcome.sent = sent;
    Ok(outcome)
}

/// One statement was sent, it has a `$n` placeholder, and without its placeholders it
/// contains none of the values.
fn bound_not_spliced(sent: &[String], values: &ParamValues) -> Check {
    let [statement] = sent else {
        return Check::new(false, format!("expected one statement sent, got {sent:?}"));
    };
    let without_placeholders: String = statement
        .split('$')
        .enumerate()
        .map(|(i, part)| match i {
            0 => part,
            _ => part.trim_start_matches(|c: char| c.is_ascii_digit()),
        })
        .collect();
    let spliced = values
        .values()
        .flatten()
        .any(|value| without_placeholders.contains(value.as_str()));
    Check::new(
        without_placeholders.len() < statement.len() && !spliced,
        format!("sent: {statement:?}"),
    )
}

fn blocked_as_write(result: &StatementResult, sent: &[String]) -> Check {
    let message = result.outcome.as_ref().err().map(ToString::to_string);
    let blocked = matches!(result.outcome, Err(CoreError::ReadOnly(_)));
    let names_option = message
        .as_deref()
        .is_some_and(|m| m.contains("Read-only option"));
    Check::new(
        blocked && names_option && sent.is_empty(),
        format!("error: {message:?}; sent: {sent:?}"),
    )
}

/// The result's first column, row by row.
fn row_values(result: &StatementResult, expected: &[&str]) -> Check {
    let rows: Option<Vec<Option<String>>> = match &result.outcome {
        Ok(ExecOutcome::Rows(set)) => Some(
            set.rows
                .iter()
                .map(|row| row.first().cloned().flatten())
                .collect(),
        ),
        _ => None,
    };
    let matches = rows.as_ref().is_some_and(|rows| {
        rows.len() == expected.len()
            && rows
                .iter()
                .zip(expected)
                .all(|(row, value)| row.as_deref() == Some(*value))
    });
    Check::new(
        matches,
        format!(
            "rows: {rows:?}; outcome: {:?}",
            result.outcome.as_ref().err()
        ),
    )
}
