//! Function and procedure statements. The server writes the statement that recreates a
//! routine; DataForge only adjusts its spelling.

use super::object::{drop_statement, rename_statement};
use crate::lexer::{TokenKind, tokenize};
use crate::quote::{ident, qualified};

/// Which of the two a routine is: each is dropped and renamed by its own keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineKind {
    Function,
    Procedure,
}

impl RoutineKind {
    pub(super) fn keyword(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Procedure => "procedure",
        }
    }
}

/// `arguments` are the identity arguments, written as given: they tell one overload from
/// another.
pub fn drop_routine(
    kind: RoutineKind,
    schema: &str,
    name: &str,
    arguments: &str,
    if_exists: bool,
    cascade: bool,
) -> String {
    let signature = routine_signature(schema, name, arguments);
    drop_statement(kind.keyword(), &signature, if_exists, cascade)
}

/// The routine stays in its schema: `new_name` is a bare name.
pub fn rename_routine(
    kind: RoutineKind,
    schema: &str,
    name: &str,
    arguments: &str,
    new_name: &str,
) -> String {
    let signature = routine_signature(schema, name, arguments);
    rename_statement(kind.keyword(), &signature, &ident(new_name))
}

/// What tells the routine apart from its overloads.
pub fn routine_signature(schema: &str, name: &str, arguments: &str) -> String {
    format!("{}({arguments})", qualified(schema, name))
}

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
    fn drops_and_renames_one_overload() {
        use RoutineKind::{Function, Procedure};
        let cases = [
            (
                drop_routine(Function, "s", "f", "integer, text", false, false),
                "drop function s.f(integer, text)",
            ),
            (
                drop_routine(Procedure, "Sales", "order", "", true, true),
                "drop procedure if exists \"Sales\".\"order\"() cascade",
            ),
            (
                rename_routine(Function, "s", "f", "", "New Name"),
                "alter function s.f() rename to \"New Name\"",
            ),
            (
                rename_routine(Procedure, "s", "a\"b", "IN x integer", "g"),
                "alter procedure s.\"a\"\"b\"(IN x integer) rename to g",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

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
