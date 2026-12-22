//! `switch_schema`: switch a query tab's current schema, then run and complete in it.

use df_core::completion::complete;
use df_core::{Explorer, ParamValues, StatementResult, TxMode};
use df_driver_api::ExecOutcome;
use df_sql::quote;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, open_query_tab, open_session, report_checks,
};
use crate::case::Case;
use crate::env::Env;

const COMPLETION_TEXT: &str = "select * from ";

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["schema", "then"])?;
    let schema = params.str("schema")?;
    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    tab.switch_schema(schema).await?;
    let result = tab
        .run_statement(params.str("then")?, &ParamValues::new())
        .await;

    let mut explorer = Explorer::new(open_session(env, None).await?);
    let offered = complete(
        COMPLETION_TEXT,
        COMPLETION_TEXT.len(),
        tab.current_schema(),
        &mut explorer,
    )
    .await?;
    let inserts: Vec<&str> = offered.iter().map(|s| s.insert.as_str()).collect();
    let tables = native_tables(env, schema).await?;

    let mut sent = tab.take_sent();
    sent.extend(explorer.take_sent());
    Ok(OpOutcome {
        sent,
        error: result.outcome.as_ref().err().map(ToString::to_string),
        report: report_checks(case, |line| {
            if line == "completion after `from ` offers the tables of sales first" {
                Some(offered_first(&inserts, &tables))
            } else {
                line.parse::<u64>().ok().map(|_| count(line, &result))
            }
        }),
        ..OpOutcome::default()
    })
}

/// The schema's tables as the server lists them, written as completion inserts them.
async fn native_tables(env: &Env, schema: &str) -> Result<Vec<String>, OpError> {
    let sql = format!(
        "select c.relname from pg_class c join pg_namespace n on n.oid = c.relnamespace \
         where n.nspname = {} and c.relkind in ('r', 'p', 'f') and not c.relispartition",
        quote::literal(schema)
    );
    let rows = env.native.rows(&sql).await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .map(|table| quote::qualified(schema, &table))
        .collect())
}

fn count(expected: &str, result: &StatementResult) -> Check {
    let value = match &result.outcome {
        Ok(ExecOutcome::Rows(set)) => set.rows.first().and_then(|row| row.first()?.as_deref()),
        _ => None,
    };
    Check::equals(expected, value.unwrap_or("no value"))
}

/// Every one of the schema's `tables` comes before anything else offered.
fn offered_first(offered: &[&str], tables: &[String]) -> Check {
    let first = offered.iter().take(tables.len());
    let ok = !tables.is_empty()
        && offered.len() >= tables.len()
        && first.clone().all(|name| tables.iter().any(|t| t == name));
    Check::new(
        ok,
        format!("app suggests first: {:?}", first.collect::<Vec<_>>()),
    )
}
