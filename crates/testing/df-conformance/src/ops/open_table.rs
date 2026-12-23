//! `open_table`: open a table tab and look at its first page.

use std::cmp::Ordering;
use std::time::Instant;

use df_core::grid::Window;

use super::{Check, OpResult, Params, open_grid, open_session, report_checks, split_table};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "page_size"])?;
    let table = params.str("table")?;
    let page_size = usize::try_from(params.u64("page_size")?)?;

    // Measured on a connected data source, as the user sees it when opening a table.
    let session = open_session(env, None).await?;
    let started = Instant::now();
    let mut grid = open_grid(env, session, table, page_size).await?;
    let first_rows_ms = started.elapsed().as_secs_f64() * 1000.0;

    let window = grid.window().clone();
    // The extra row asked for to learn whether more exist was read too.
    let rows_fetched = window.rows.len() + usize::from(window.has_more);
    let (schema, name) = split_table(table)?;
    let key = env.native.primary_key(schema, name).await?;
    let counter = grid.row_counter();

    let mut outcome = super::OpOutcome {
        sent: grid.take_sent(),
        ..Default::default()
    };
    let limit_clause = format!("limit {}", page_size + 1);
    let asked_for_page_plus_one = outcome
        .sent
        .iter()
        .any(|sql| sql.starts_with("select * from") && sql.contains(&limit_clause));
    outcome
        .measured
        .insert("first_rows_ms_max".into(), first_rows_ms);
    outcome
        .measured
        .insert("rows_fetched_max".into(), rows_fetched as f64);
    outcome.report = report_checks(case, |line| {
        if let Some((rows, rest)) = line.split_once(" rows are shown, ") {
            let columns = rest.split_once(" columns")?.0;
            let sorted = is_sorted_by(&window, &key);
            return Some(Check::new(
                rows.parse() == Ok(window.rows.len())
                    && columns.parse() == Ok(window.columns.len())
                    && sorted,
                format!(
                    "{} rows, {} columns, sorted by primary key {key:?}: {sorted}",
                    window.rows.len(),
                    window.columns.len()
                ),
            ));
        }
        match line {
            "the row counter says more rows exist without stating a total (e.g. 501+)" => Some(
                Check::new(counter.ends_with('+'), format!("row counter: {counter}")),
            ),
            "the fetch asks the server for at most page_size + 1 rows" => Some(Check::new(
                asked_for_page_plus_one && rows_fetched <= page_size + 1,
                format!(
                    "`{limit_clause}` sent: {asked_for_page_plus_one}; rows read: {rows_fetched}"
                ),
            )),
            _ => None,
        }
    });
    Ok(outcome)
}

/// Rows ascend by the `key` columns, compared as numbers when both values are numbers.
fn is_sorted_by(window: &Window, key: &[String]) -> bool {
    let positions: Option<Vec<usize>> = key
        .iter()
        .map(|k| window.columns.iter().position(|c| &c.name == k))
        .collect();
    let Some(positions) = positions.filter(|p| !p.is_empty()) else {
        return false;
    };
    window.rows.windows(2).all(|pair| {
        let ordering = positions
            .iter()
            .map(|&i| compare(pair[0][i].as_deref(), pair[1][i].as_deref()))
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal);
        ordering == Ordering::Less
    })
}

fn compare(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a.map(str::parse::<f64>), b.map(str::parse::<f64>)) {
        (Some(Ok(x)), Some(Ok(y))) => x.total_cmp(&y),
        _ => a.cmp(&b),
    }
}
