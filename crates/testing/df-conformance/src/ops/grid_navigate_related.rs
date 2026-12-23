//! `grid_navigate_related`: from a foreign key cell of a table tab, open the row it
//! points to.

use anyhow::anyhow;
use df_core::{ParamValues, TableGrid};
use df_sql::quote;

use super::grid_edit::find_row;
use super::{
    Check, DEFAULT_PAGE_SIZE, OpOutcome, OpResult, Params, open_grid, open_session, report_checks,
    split_table,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "row_key", "column"])?;
    let table = params.str("table")?;
    let row_key = params.values("row_key")?;
    let column = params.str("column")?;

    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        table,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    // A row beyond the first page is found the way a user would: by filtering to it.
    if find_row(grid.window(), &row_key).is_none() {
        grid.apply(&filter_on(&row_key), "").await?;
    }
    let row = find_row(grid.window(), &row_key)
        .ok_or_else(|| anyhow!("no row {row_key:?} in {table}"))?;

    let related = grid
        .open_related(open_session(env, None).await?, row, column)
        .await;
    let mut sent = grid.take_sent();
    let (mut related, error) = match related {
        Ok(related) => (Some(related), None),
        Err(refused) => (None, Some(refused.to_string())),
    };
    let opened = related
        .as_mut()
        .map(TableGrid::take_sent)
        .unwrap_or_default();

    let report = report_checks(case, |line| {
        // "a grid of <table> opens with exactly one row, <column> <value>"
        let (target, expected) = line
            .strip_prefix("a grid of ")?
            .split_once(" opens with exactly one row, ")?;
        let (name, value) = expected.split_once(' ')?;
        let (schema, target) = split_table(target).ok()?;
        let from = format!("select * from {} ", quote::qualified(schema, target));
        let window = related.as_ref().map(TableGrid::window);
        let ok = window.is_some_and(|window| {
            let key = ParamValues::from([(name.to_owned(), Some(value.to_owned()))]);
            window.rows.len() == 1 && !window.has_more && find_row(window, &key) == Some(0)
        }) && opened.iter().any(|sql| sql.starts_with(&from));
        Some(Check::new(
            ok,
            format!(
                "sent: {opened:?}; rows shown: {:?}",
                window.map(|w| &w.rows)
            ),
        ))
    });
    sent.extend(opened);
    Ok(OpOutcome {
        sent,
        error,
        report,
        ..OpOutcome::default()
    })
}

/// The WHERE a user would type to see only the row holding `values`.
fn filter_on(values: &ParamValues) -> String {
    values
        .iter()
        .map(|(column, value)| match value {
            Some(value) => format!("{} = {}", quote::ident(column), quote::literal(value)),
            None => format!("{} is null", quote::ident(column)),
        })
        .collect::<Vec<_>>()
        .join(" and ")
}
