//! The plan as the text the server wrote.

use df_driver_api::{DriverError, Engine, ErrorKind, ExecOutcome};
use df_sql::Dialect;
use df_sql::explain::{ExplainOptions, analyze_mariadb, explain};

use crate::{CoreError, QueryTab};

/// The server's `explain` output for `statement`, unparsed: one line per row it
/// returned, indentation included. `engine` is the one `tab` is connected to. An engine
/// without a plan, an option it lacks and more than one statement are refused before
/// anything is sent.
pub async fn raw_plan(
    engine: Engine,
    tab: &mut QueryTab,
    statement: &str,
    options: ExplainOptions,
) -> Result<String, CoreError> {
    let sql = explain_sql(engine, statement, options)?;
    let result = tab.run_to_end(&sql).await;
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

pub(super) fn explain_sql(
    engine: Engine,
    statement: &str,
    options: ExplainOptions,
) -> Result<String, CoreError> {
    let unsupported = |option| CoreError::UnsupportedOption { engine, option };
    let dialect = match engine {
        Engine::Postgres => Dialect::Postgres,
        Engine::MySql => Dialect::MySql,
        // Of its plans only the analyzed one can be read so far.
        Engine::MariaDb if options.analyze => Dialect::MySql,
        Engine::MariaDb | Engine::Sqlite | Engine::SqlServer | Engine::MongoDb | Engine::Redis => {
            return Err(unsupported("explain"));
        }
    };
    // The MySQL driver sends what it cannot prepare as plain text, where a second
    // statement would run.
    if df_sql::split_as(dialect, statement).len() > 1 {
        return Err(CoreError::from(DriverError::new(
            ErrorKind::Unsupported,
            "explain takes one statement: select only one",
        )));
    }
    if engine == Engine::MariaDb {
        return Ok(analyze_mariadb(statement));
    }
    // Of the two engines that get here, only MySQL lacks an option.
    explain(dialect, statement, options).ok_or_else(|| unsupported("costs off"))
}

#[cfg(test)]
pub(super) mod tests;
