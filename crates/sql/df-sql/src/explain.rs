//! PostgreSQL's `explain` of a statement.

/// The `explain` options a caller chooses; the default is the server's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExplainOptions {
    /// Estimated costs, rows and width on each plan line.
    pub costs: bool,
    pub format: ExplainFormat,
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
        }
    }
}

/// `statement` is the user's SQL and is appended unchanged.
///
/// The option list is always written, even for the defaults: without it a statement
/// starting with `analyze` would be read as an option of `explain`, and be executed.
pub fn explain(statement: &str, options: ExplainOptions) -> String {
    let costs = if options.costs { "on" } else { "off" };
    let format = match options.format {
        ExplainFormat::Text => "",
        ExplainFormat::Json => ", format json",
    };
    format!("explain (costs {costs}{format}) {statement}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_COSTS: ExplainOptions = ExplainOptions {
        costs: false,
        format: ExplainFormat::Text,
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
}
