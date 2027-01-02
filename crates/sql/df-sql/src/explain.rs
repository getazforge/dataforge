//! `explain` of a statement, as each server writes it.

use crate::Dialect;

/// The `explain` options a caller chooses; the default is the server's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExplainOptions {
    /// Estimated costs, rows and width on each plan line. MySQL always writes them.
    pub costs: bool,
    pub format: ExplainFormat,
    /// Runs the statement, and adds the rows and times it really took.
    pub analyze: bool,
}

/// How the server writes the plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExplainFormat {
    /// Indented lines, one per row.
    #[default]
    Text,
    /// One JSON document in a single row.
    Json,
}

impl Default for ExplainOptions {
    fn default() -> Self {
        Self {
            costs: true,
            format: ExplainFormat::Text,
            analyze: false,
        }
    }
}

/// Reads which shape of `explain format=json` a MySQL session writes: 1, the query
/// blocks, or 2, the tree of steps that `format=tree` prints.
pub const READ_MYSQL_JSON_VERSION: &str = "select @@session.explain_json_format_version";

/// Chooses that shape for the MySQL session.
pub fn set_mysql_json_version(version: u8) -> String {
    format!("set session explain_json_format_version = {version}")
}

/// Makes a SQL Server session answer every statement with its estimated plan, as XML,
/// instead of running it. Each of the two must be alone in its batch.
pub const SET_MSSQL_SHOWPLAN_ON: &str = "set showplan_xml on";

/// Has the session run statements again.
pub const SET_MSSQL_SHOWPLAN_OFF: &str = "set showplan_xml off";

/// `statement` is the user's SQL and is appended unchanged. `None` when `dialect` cannot
/// ask for that plan: SQLite, SQL Server, and MySQL without costs.
///
/// What comes before `statement` is always a complete option list, even for the defaults:
/// without it a statement starting with `analyze` would be read as an option of `explain`,
/// and be executed. Only [`ExplainOptions::analyze`] executes it.
pub fn explain(dialect: Dialect, statement: &str, options: ExplainOptions) -> Option<String> {
    let clause = match dialect {
        Dialect::Postgres => postgres(options),
        Dialect::MySql => mysql(options)?,
        Dialect::Sqlite | Dialect::SqlServer => return None,
    };
    Some(format!("explain {clause} {statement}"))
}

/// MariaDB's plan of `statement` with the rows and times it really took, as JSON. It runs
/// the statement. MariaDB has no `explain analyze`.
pub fn analyze_mariadb(statement: &str) -> String {
    format!("analyze format=json {statement}")
}

fn postgres(options: ExplainOptions) -> String {
    let analyze = if options.analyze {
        "analyze, buffers, "
    } else {
        ""
    };
    let costs = if options.costs { "on" } else { "off" };
    let format = match options.format {
        ExplainFormat::Text => "",
        ExplainFormat::Json => ", format json",
    };
    format!("({analyze}costs {costs}{format})")
}

/// The format is named even for text, which is MySQL's `tree`: the server's own default
/// is a setting of the session.
fn mysql(options: ExplainOptions) -> Option<String> {
    let format = match options.format {
        ExplainFormat::Text => "tree",
        ExplainFormat::Json => "json",
    };
    let analyze = if options.analyze { "analyze " } else { "" };
    options.costs.then(|| format!("{analyze}format={format}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The PostgreSQL text.
    fn explain(statement: &str, options: ExplainOptions) -> String {
        super::explain(Dialect::Postgres, statement, options).expect("PostgreSQL takes it")
    }

    fn mysql_text(statement: &str, options: ExplainOptions) -> Option<String> {
        super::explain(Dialect::MySql, statement, options)
    }

    const NO_COSTS: ExplainOptions = ExplainOptions {
        costs: false,
        format: ExplainFormat::Text,
        analyze: false,
    };

    #[test]
    fn the_option_list_is_written_even_for_the_defaults() {
        assert_eq!(
            explain("select 1", ExplainOptions::default()),
            "explain (costs on) select 1"
        );
        assert_eq!(
            explain("select 1", NO_COSTS),
            "explain (costs off) select 1"
        );
    }

    #[test]
    fn json_is_asked_for_in_the_option_list() {
        let json = ExplainOptions {
            format: ExplainFormat::Json,
            ..ExplainOptions::default()
        };
        assert_eq!(
            explain("select 1", json),
            "explain (costs on, format json) select 1"
        );
    }

    #[test]
    fn the_statement_is_not_rewritten() {
        assert_eq!(
            explain("select ';';  ", NO_COSTS),
            "explain (costs off) select ';';  "
        );
    }

    #[test]
    fn mysql_is_asked_for_a_named_format() {
        let json = ExplainOptions {
            format: ExplainFormat::Json,
            ..ExplainOptions::default()
        };
        assert_eq!(
            mysql_text("select 1;", ExplainOptions::default()).as_deref(),
            Some("explain format=tree select 1;")
        );
        assert_eq!(
            mysql_text("select 1", json).as_deref(),
            Some("explain format=json select 1")
        );
    }

    #[test]
    fn only_analyze_asks_for_the_real_figures() {
        let analyzed = ExplainOptions {
            format: ExplainFormat::Json,
            analyze: true,
            ..ExplainOptions::default()
        };
        assert_eq!(
            explain("select 1", analyzed),
            "explain (analyze, buffers, costs on, format json) select 1"
        );
        assert_eq!(
            mysql_text("select 1", analyzed).as_deref(),
            Some("explain analyze format=json select 1")
        );
        assert_eq!(analyze_mariadb("select 1"), "analyze format=json select 1");
    }

    #[test]
    fn a_statement_starting_with_analyze_stays_behind_the_mysql_format() {
        assert_eq!(
            mysql_text("analyze delete from t", ExplainOptions::default()).as_deref(),
            Some("explain format=tree analyze delete from t")
        );
    }

    #[test]
    fn a_plan_the_server_cannot_give_has_no_text() {
        assert_eq!(mysql_text("select 1", NO_COSTS), None);
        assert_eq!(
            super::explain(Dialect::Sqlite, "select 1", ExplainOptions::default()),
            None
        );
    }
}
