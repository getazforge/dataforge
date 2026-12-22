//! `run_twice`: rerun a statement in one query tab, with results opening new tabs or
//! reusing the current one.

use df_core::query::{ResultTab, ResultTabs};
use df_core::{QueryTab, TxMode};

use super::{Check, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["statement", "open_results_in_new_tab"])?;
    let statement = params.str("statement")?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let mut results = ResultTabs::default();
    let mut error = None;
    let (mut on, mut off) = (None, None);

    for new_tab in params.bools("open_results_in_new_tab")? {
        let before = results.tabs().len();
        let runs = if new_tab { 2 } else { 1 };
        for _ in 0..runs {
            let failed = show_run(&mut tab, &mut results, statement, new_tab).await;
            error = error.or(failed);
        }
        if new_tab {
            on = Some(two_tabs(results.tabs(), error.as_deref()));
        } else {
            off = Some(no_tab_added(before, results.tabs(), error.as_deref()));
        }
    }

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error,
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| match line {
        "on: two result tabs, the second with a numeric suffix" => on.take(),
        "off: a further run adds no tab" => off.take(),
        _ => None,
    });
    Ok(outcome)
}

/// Runs the statement once and shows its result; returns the error of a failed run.
async fn show_run(
    tab: &mut QueryTab,
    results: &mut ResultTabs,
    statement: &str,
    new_tab: bool,
) -> Option<String> {
    let result = tab.run_statement(statement, &Default::default()).await;
    let error = result.outcome.as_ref().err().map(ToString::to_string);
    results.show(result, new_tab);
    error
}

fn two_tabs(tabs: &[ResultTab], error: Option<&str>) -> Check {
    let suffixed = matches!(tabs, [first, second] if second.title == format!("{} 2", first.title));
    Check::new(suffixed && error.is_none(), detail(tabs, error))
}

/// A run that failed would add no tab either, so it does not count.
fn no_tab_added(before: usize, tabs: &[ResultTab], error: Option<&str>) -> Check {
    let kept = before > 0 && tabs.len() == before;
    Check::new(kept && error.is_none(), detail(tabs, error))
}

fn detail(tabs: &[ResultTab], error: Option<&str>) -> String {
    let titles: Vec<&str> = tabs.iter().map(|tab| tab.title.as_str()).collect();
    format!("result tabs: {titles:?}; error: {error:?}")
}
