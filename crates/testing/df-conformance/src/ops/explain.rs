//! `explain`: the plan of a statement as a query tab shows it, either as the server's
//! text or as a tree of operators.

mod tree;

use df_core::TxMode;
use df_core::plan::raw_plan;
use df_sql::explain::ExplainOptions;

use super::{Check, OpError, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    match params.opt_str("view")? {
        Some("raw") => raw(env, case, params).await,
        None => tree::run(env, case, params).await,
        Some(view) => Err(OpError::Pending(format!(
            "the `{view}` view of a plan is not implemented"
        ))),
    }
}

async fn raw(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "view", "options"])?;
    let statement = params.str("statement")?;
    let mut options = ExplainOptions::default();
    if params.has("options") {
        let chosen = params.mapping("options")?;
        chosen.only(&["costs"])?;
        options.costs = chosen.bool("costs", options.costs)?;
    }

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let engine = env.default_profile().config.engine;
    let plan = raw_plan(engine, &mut tab, statement, options).await;
    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: plan.as_ref().err().map(ToString::to_string),
        ..OpOutcome::default()
    };

    // Written here, not with the builder under test.
    let clause = if options.costs { "" } else { " (costs off)" };
    let server: Vec<String> = env
        .native
        .rows(&format!("explain{clause} {statement}"))
        .await?
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .collect();

    outcome.report = report_checks(case, |line| match line {
        "the text equals the rows returned by EXPLAIN, line for line, indentation included" => {
            Some(same_lines(plan.as_deref().unwrap_or_default(), &server))
        }
        _ => None,
    });
    Ok(outcome)
}

fn same_lines(plan: &str, server: &[String]) -> Check {
    let shown: Vec<&str> = plan.split('\n').collect();
    Check::new(
        !server.is_empty() && shown == server,
        format!("app shows: {shown:?}; server returned: {server:?}"),
    )
}
