//! `inspect`: what the editor marks in a text before it runs, and then what the server
//! says when it does run.

use std::ops::Range;

use df_core::diagnostics::unknown_tables;
use df_core::schema::dialect_of;
use df_core::{Explorer, ParamValues, TxMode};

use df_sql::Dialect;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, open_query_tab, open_session, report_checks,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text"])?;
    let text = params.str("text")?;
    let dialect = dialect_of(env.default_profile().config.engine)?;
    let explorer = load_metadata(env).await?;
    let report = report_checks(case, |line| check(line, dialect, text, &explorer));

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let result = tab.run_statement(text, &ParamValues::new()).await;
    Ok(OpOutcome {
        sent: tab.take_sent(),
        error: result.outcome.err().map(|err| err.to_string()),
        report,
        ..OpOutcome::default()
    })
}

/// An explorer on its own session with every schema listed, as the tree caches them.
async fn load_metadata(env: &Env) -> Result<Explorer, OpError> {
    let mut explorer = Explorer::new(open_session(env, None).await?);
    for schema in explorer.schemas().await? {
        explorer.schema(&schema).await?;
    }
    Ok(explorer)
}

fn check(line: &str, dialect: Dialect, text: &str, explorer: &Explorer) -> Option<Check> {
    if let Some(name) = line
        .strip_prefix("one problem is reported on the range of `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        let start = text.find(name)?;
        let problems = unknown_tables(dialect, text, explorer);
        let range = start..start + name.len();
        return Some(reports(&problems, std::slice::from_ref(&range)));
    }
    let other = line.strip_prefix('`')?.strip_suffix("` reports none")?;
    Some(reports(&unknown_tables(dialect, other, explorer), &[]))
}

fn reports(problems: &[Range<usize>], expected: &[Range<usize>]) -> Check {
    Check::new(
        problems == expected,
        format!("problems at {problems:?}, expected {expected:?}"),
    )
}
