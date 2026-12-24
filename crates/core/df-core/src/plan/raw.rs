//! Query plans, as the server explains them.

use df_driver_api::ExecOutcome;
use df_sql::explain::{ExplainOptions, explain};

use crate::{CoreError, QueryTab};

/// The server's `explain` output for `statement`, unparsed: one line per row it
/// returned, indentation included.
pub async fn raw_plan(
    tab: &mut QueryTab,
    statement: &str,
    options: ExplainOptions,
) -> Result<String, CoreError> {
    let result = tab.run_to_end(&explain(statement, options)).await;
    let rows = match result.outcome? {
        ExecOutcome::Rows(set) => set.rows,
        // `explain` always returns rows, so there is no plan text to lose here.
        ExecOutcome::Command { .. } => Vec::new(),
    };
    let lines: Vec<String> = rows
        .into_iter()
        .map(|row| row.into_iter().next().flatten().unwrap_or_default())
        .collect();
    Ok(lines.join("\n"))
}
