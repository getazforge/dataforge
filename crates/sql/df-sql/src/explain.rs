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
pub fn explain(statement: &str, options: ExplainOptions) -> String {
    let mut list = Vec::new();
    if !options.costs {
        list.push("costs off");
    }
    if list.is_empty() {
        format!("explain {statement}")
    } else {
        format!("explain ({}) {statement}", list.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_appear_only_when_they_differ_from_the_server_default() {
        assert_eq!(
            explain("select 1", ExplainOptions::default()),
            "explain select 1"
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
