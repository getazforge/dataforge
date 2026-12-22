//! `refactor_extract_cte`, `refactor_inline` and `refactor_rename`: rewrite a statement,
//! then check that the server runs the result with the columns it should have.

use anyhow::anyhow;
use df_core::{QueryTab, TxMode};
use df_driver_api::ExecOutcome;
use df_sql::refactor::{extract_cte, inline_cte, rename_cte};

use super::{Check, OpError, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    let statement = params.str("statement")?;
    let rewritten = match case.action.op.as_str() {
        "refactor_extract_cte" => {
            params.only(&["statement", "target_subquery_alias"])?;
            extract_cte(statement, params.str("target_subquery_alias")?)
        }
        "refactor_inline" => {
            params.only(&["statement", "target"])?;
            inline_cte(statement, params.str("target")?)
        }
        "refactor_rename" => {
            params.only(&["statement", "target", "new_name"])?;
            rename_cte(statement, params.str("target")?, params.str("new_name")?)
        }
        other => {
            return Err(OpError::Failed(anyhow!("`{other}` is not a refactoring")));
        }
    };
    let rewritten = match rewritten {
        Ok(text) => text,
        Err(err) => {
            return Ok(OpOutcome {
                error: Some(err.to_string()),
                ..OpOutcome::default()
            });
        }
    };

    let mut tab = open_query_tab(env, TxMode::Auto, true).await?;
    let before = columns(&mut tab, statement).await;
    let after = columns(&mut tab, &rewritten).await;
    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        error: after.as_ref().err().cloned(),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| {
        let rest = line.strip_prefix("the rewritten text is `")?;
        let (expected, rest) = rest.split_once('`')?;
        // The columns the line names, or else those of the statement as it was.
        let wanted = match rest.split_once("returns exactly the column `") {
            Some((_, column)) => Ok(vec![column.split('`').next()?.to_owned()]),
            None => before.clone(),
        };
        Some(Check::new(
            squeeze(expected) == squeeze(&rewritten) && after.is_ok() && after == wanted,
            format!("rewritten: {rewritten:?}; columns: {after:?}, wanted {wanted:?}"),
        ))
    });
    Ok(outcome)
}

/// The names of the columns `sql` returns, or the error it raises.
async fn columns(tab: &mut QueryTab, sql: &str) -> Result<Vec<String>, String> {
    match tab.run_statement(sql, &Default::default()).await.outcome {
        Ok(ExecOutcome::Rows(set)) => Ok(set.columns.into_iter().map(|c| c.name).collect()),
        Ok(other) => Err(format!("no rows: {other:?}")),
        Err(err) => Err(err.to_string()),
    }
}

fn squeeze(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}
