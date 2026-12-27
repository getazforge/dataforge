//! Which statements only read the diagnostics area: what the server said about the
//! statement before them.

use df_sql::Statement;

/// The longest of the openings looked for: `show count(*) warnings`.
const OPENING_TOKENS: usize = 6;

/// Whether `sql` is one statement that reads the diagnostics. The session takes several
/// statements in one plain text, so any `;` before the end makes this say no.
pub(crate) fn is_read(sql: &str) -> bool {
    if sql
        .trim_end_matches(|c: char| c == ';' || c.is_whitespace())
        .contains(';')
    {
        return false;
    }
    let statement = Statement {
        span: 0..sql.len(),
        text: sql,
    };
    let tokens = statement.leading_tokens(OPENING_TOKENS);
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    match tokens.as_slice() {
        ["show", "warnings" | "errors", ..]
        | ["show", "count", "(", "*", ")", "warnings" | "errors"]
        | ["get", "diagnostics", ..]
        | ["get", "current" | "stacked", "diagnostics", ..] => true,
        ["select", "@", "@", variable @ ..] => {
            let name = match variable {
                ["session" | "local", ".", name, ..] => name,
                [name, ..] => name,
                [] => return false,
            };
            matches!(*name, "warning_count" | "error_count")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_statements_that_read_the_diagnostics() {
        for sql in [
            "show warnings",
            "SHOW ERRORS limit 1, 2;",
            "/* a */ show count(*) warnings",
            "show count( * ) errors ; ",
            "select @@warning_count",
            "select @@Error_Count as n",
            "select @@session.warning_count, @@error_count",
            "select @@local.error_count",
            "get diagnostics @n = number",
            "get current diagnostics condition 1 @m = message_text",
            "get stacked diagnostics @n = row_count",
        ] {
            assert!(is_read(sql), "{sql}");
        }
    }

    #[test]
    fn leaves_the_rest_to_be_prepared() {
        for sql in [
            "",
            "show tables",
            "show count(*) from t",
            "select warning_count from t",
            "select @@version",
            "select @@",
            "select 1, @@warning_count",
            "show warnings; drop table t",
            "select @@warning_count;select 2;",
            // Comments the lexer reads other than MySQL does must not hide a second one.
            "show warnings /* /* */ ; drop table t; -- */",
            "show warnings --1; drop table t",
        ] {
            assert!(!is_read(sql), "{sql}");
        }
    }
}
