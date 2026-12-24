//! PostgreSQL's `explain` of a statement.

/// The `explain` options a caller chooses; the default is the server's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExplainOptions {
    /// Estimated costs, rows and width on each plan line.
    pub costs: bool,
}

impl Default for ExplainOptions {
    fn default() -> Self {
        Self { costs: true }
    }
}

/// `statement` is the user's SQL and is appended unchanged.
///
/// The option list is always written, even for the defaults: without it a statement
/// starting with `analyze` would be read as an option of `explain`, and be executed.
pub fn explain(statement: &str, options: ExplainOptions) -> String {
    let costs = if options.costs { "on" } else { "off" };
    format!("explain (costs {costs}) {statement}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_option_list_is_written_even_for_the_defaults() {
        assert_eq!(
            explain("select 1", ExplainOptions::default()),
            "explain (costs on) select 1"
        );
        assert_eq!(
            explain("select 1", ExplainOptions { costs: false }),
            "explain (costs off) select 1"
        );
    }

    #[test]
    fn the_statement_is_not_rewritten() {
        assert_eq!(
            explain("select ';';  ", ExplainOptions { costs: false }),
            "explain (costs off) select ';';  "
        );
    }
}
