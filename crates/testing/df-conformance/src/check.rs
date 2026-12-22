//! Compares an operation's outcome with the case's `expect` block.

use anyhow::Result;
use df_driver_api::{ExecOutcome, Session};
use regex::Regex;

use crate::case::Case;
use crate::env::{Env, TextRows};
use crate::ops::OpOutcome;

/// Rows read per state query; state queries are small by design.
const STATE_ROWS: usize = 10_000;

/// What checking a case found.
#[derive(Debug, Default)]
pub struct Findings {
    /// Expectations that were checked and not met.
    pub failures: Vec<String>,
    /// Report lines the operation cannot check yet.
    pub unchecked: Vec<String>,
}

pub async fn findings(env: &Env, case: &Case, mut outcome: OpOutcome) -> Result<Findings> {
    let mut findings = Findings::default();
    let failures = &mut findings.failures;
    check_emitted_sql(case, &outcome.sent, failures)?;
    check_error(case, outcome.error.as_deref(), failures);
    for state in &case.expect.state {
        let rows = match outcome.state_session.as_mut() {
            Some(session) => app_rows(session.as_mut(), &state.query).await,
            None => env.native.rows(&state.query).await,
        };
        match rows {
            Ok(rows) if rows == state.expected_rows() => {}
            Ok(rows) => failures.push(format!("state `{}` returned {rows:?}", state.query)),
            Err(err) => failures.push(format!("state `{}` failed: {err:#}", state.query)),
        }
    }
    for (line, check) in case.expect.report.iter().zip(&outcome.report) {
        match check {
            Some(check) if !check.ok => {
                failures.push(format!("report \"{line}\": {}", check.detail))
            }
            Some(_) => {}
            None => findings
                .unchecked
                .push(format!("report line not checked yet: \"{line}\"")),
        }
    }
    check_limits(case, &outcome, &mut findings.failures);
    check_golden(env, case, outcome.output.as_deref(), &mut findings)?;
    Ok(findings)
}

/// Measured values next to their limits, for the run log.
pub fn limit_lines(case: &Case, outcome: &OpOutcome) -> Vec<String> {
    case.expect
        .limits
        .iter()
        .filter_map(|(name, max)| {
            outcome
                .measured
                .get(name)
                .map(|value| format!("{name}: {value:.1} (limit {max})"))
        })
        .collect()
}

fn check_emitted_sql(case: &Case, sent: &[String], failures: &mut Vec<String>) -> Result<()> {
    let normalised: Vec<String> = sent
        .iter()
        .map(|sql| sql.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    for pattern in &case.expect.emitted_sql {
        let regex = Regex::new(pattern)?;
        if !normalised.iter().any(|sql| regex.is_match(sql)) {
            failures.push(format!(
                "no statement sent matches /{pattern}/; sent: {normalised:?}"
            ));
        }
    }
    Ok(())
}

fn check_error(case: &Case, error: Option<&str>, failures: &mut Vec<String>) {
    match (&case.expect.error, error) {
        (Some(expected), Some(actual)) if actual.contains(expected.as_str()) => {}
        (Some(expected), actual) => failures.push(format!(
            "expected error containing `{expected}`, got {actual:?}"
        )),
        (None, Some(actual)) => failures.push(format!("unexpected error: {actual}")),
        (None, None) => {}
    }
}

fn check_limits(case: &Case, outcome: &OpOutcome, failures: &mut Vec<String>) {
    for (name, max) in &case.expect.limits {
        match outcome.measured.get(name) {
            _ if !is_upper_bound(name) => {
                failures.push(format!("limit `{name}` has no known direction"))
            }
            None => failures.push(format!("limit `{name}` was not measured")),
            Some(value) if value > max => {
                failures.push(format!("limit `{name}`: {value:.1} exceeds {max}"))
            }
            Some(_) => {}
        }
    }
}

/// `rows_max`, or with the size it applies to: `find_ms_max_for_1m_cells`.
fn is_upper_bound(name: &str) -> bool {
    name.ends_with("_max") || name.contains("_max_for_")
}

fn check_golden(
    env: &Env,
    case: &Case,
    output: Option<&[u8]>,
    findings: &mut Findings,
) -> Result<()> {
    let Some(golden) = &case.expect.golden else {
        return Ok(());
    };
    let Some(output) = output else {
        findings.unchecked.push(format!(
            "golden file {golden} not compared: the operation produced no file"
        ));
        return Ok(());
    };
    let expected = std::fs::read(env.golden_dir.join(golden))?;
    if output != expected {
        findings.failures.push(format!(
            "output differs from {golden}: {}",
            first_difference(&expected, output)
        ));
    }
    Ok(())
}

/// The first line that differs, for the failure message.
fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    let expected = String::from_utf8_lossy(expected);
    let actual = String::from_utf8_lossy(actual);
    let mut expected_lines = expected.split('\n');
    let mut actual_lines = actual.split('\n');
    let mut line = 1;
    loop {
        match (expected_lines.next(), actual_lines.next()) {
            (Some(e), Some(a)) if e == a => line += 1,
            (e, a) => return format!("line {line}: expected {e:?}, got {a:?}"),
        }
    }
}

async fn app_rows(session: &mut dyn Session, sql: &str) -> Result<TextRows> {
    match session.execute(sql, STATE_ROWS).await? {
        ExecOutcome::Rows(rows) => Ok(rows.rows),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}
