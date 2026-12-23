//! `create schema` and `create type`/`create domain`. Types, collations, defaults and
//! check definitions are SQL and pass through unchanged; names are quoted as needed.

use super::create::{Constraint, constraint_definition};
use crate::quote::{ident, literal, qualified};

pub fn create_schema(schema: &str) -> String {
    format!("create schema if not exists {}", ident(schema))
}

/// `base_type` includes the collation, if any.
pub fn create_domain(
    schema: &str,
    name: &str,
    base_type: &str,
    default: Option<&str>,
    not_null: bool,
    checks: &[Constraint],
) -> String {
    let mut statement = format!("create domain {} as {base_type}", qualified(schema, name));
    if let Some(default) = default {
        statement.push_str(&format!(" default {default}"));
    }
    if not_null {
        statement.push_str(" not null");
    }
    for check in checks {
        statement.push(' ');
        statement.push_str(&constraint_definition(check, ident));
    }
    statement
}

/// Each attribute is its name and its type.
pub fn create_composite(schema: &str, name: &str, attributes: &[(&str, String)]) -> String {
    let attributes: Vec<String> = attributes
        .iter()
        .map(|(name, data_type)| format!("{} {data_type}", ident(name)))
        .collect();
    format!(
        "create type {} as ({})",
        qualified(schema, name),
        attributes.join(", ")
    )
}

pub fn create_enum(schema: &str, name: &str, labels: &[String]) -> String {
    let labels: Vec<String> = labels.iter().map(|label| literal(label)).collect();
    format!(
        "create type {} as enum ({})",
        qualified(schema, name),
        labels.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_schema_only_if_missing() {
        let cases = [
            ("public", "create schema if not exists public"),
            ("My Data", "create schema if not exists \"My Data\""),
        ];
        for (schema, expected) in cases {
            assert_eq!(create_schema(schema), expected);
        }
    }

    #[test]
    fn creates_a_domain_with_its_clauses() {
        let check = Constraint {
            name: "code_check".to_owned(),
            definition: "CHECK ((VALUE <> ''::text))".to_owned(),
        };
        let cases = [
            (
                ("text", None, false, Vec::new()),
                "create domain s.code as text",
            ),
            (
                ("text", Some("'x'::text"), true, vec![check]),
                "create domain s.code as text default 'x'::text not null \
                 constraint code_check CHECK ((VALUE <> ''::text))",
            ),
        ];
        for ((base, default, not_null, checks), expected) in cases {
            let actual = create_domain("s", "code", base, default, not_null, &checks);
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn creates_a_composite_type() {
        let attributes = [
            ("width", "numeric(10,2)".to_owned()),
            ("User", "text".to_owned()),
        ];
        assert_eq!(
            create_composite("s", "box", &attributes),
            "create type s.box as (width numeric(10,2), \"User\" text)"
        );
    }

    #[test]
    fn creates_an_enum_with_quoted_labels() {
        let labels = ["new".to_owned(), "won't do".to_owned()];
        assert_eq!(
            create_enum("s", "state", &labels),
            "create type s.state as enum ('new', 'won''t do')"
        );
    }
}
