//! Function and procedure statements. The server writes the statement that recreates a
//! routine; DataForge only adjusts its spelling.

use crate::lexer::{TokenKind, tokenize};

/// `sql` as the server printed it, with keywords in lower case like the SQL DataForge
/// generates. Literals, quoted names and dollar-quoted bodies stay as they are; the
/// server quotes every name that has upper case, so no name changes.
pub fn lowercase_keywords(sql: &str) -> String {
    tokenize(sql)
        .iter()
        .map(|token| match token.kind {
            TokenKind::Word => token.text(sql).to_ascii_lowercase(),
            _ => token.text(sql).to_owned(),
        })
        .collect()
}

/// A single statement without the `;` that ends it, ready to join a script.
pub fn without_terminator(statement: &str) -> &str {
    statement.trim().trim_end_matches(';').trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_keywords_only() {
        let cases = [
            (
                "CREATE OR REPLACE FUNCTION s.f()\n RETURNS integer\n LANGUAGE sql\n\
                 AS $function$SELECT 'A'$function$\n",
                "create or replace function s.f()\n returns integer\n language sql\n\
                 as $function$SELECT 'A'$function$\n",
            ),
            (
                "FUNCTION \"S\".\"F\"(a text DEFAULT 'N/A'::text) SET search_path TO 'Public'",
                "function \"S\".\"F\"(a text default 'N/A'::text) set search_path to 'Public'",
            ),
        ];
        for (sql, expected) in cases {
            assert_eq!(lowercase_keywords(sql), expected);
        }
    }

    #[test]
    fn drops_the_terminator_and_surrounding_space() {
        let cases = [
            ("select 1", "select 1"),
            (" select 1 ;\n", "select 1"),
            ("select ';'", "select ';'"),
        ];
        for (statement, expected) in cases {
            assert_eq!(without_terminator(statement), expected);
        }
    }
}
