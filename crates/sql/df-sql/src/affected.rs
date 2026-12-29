//! Which schemas a DDL statement changes, for what shows them to list them again.

use crate::lexer::{Token, TokenKind, tokenize};
use crate::quote::unquote_ident;

/// What a statement may have changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Affected {
    /// Objects of these schemas, named as they are written, without quotes. Some may not be
    /// schemas: whatever qualifies a name in the statement is among them.
    Schemas(Vec<String>),
    /// The schemas themselves, or objects of one the statement does not name.
    Unknown,
}

/// The words between the verb and the name of the object.
const BEFORE_NAME: [&str; 41] = [
    "or",
    "replace",
    "alter",
    "global",
    "local",
    "temporary",
    "temp",
    "unlogged",
    "unique",
    "clustered",
    "nonclustered",
    "fulltext",
    "spatial",
    "materialized",
    "recursive",
    "foreign",
    "external",
    "virtual",
    "constraint",
    "table",
    "view",
    "index",
    "sequence",
    "synonym",
    "type",
    "domain",
    "function",
    "procedure",
    "proc",
    "routine",
    "aggregate",
    "trigger",
    "policy",
    "rule",
    "event",
    "statistics",
    "concurrently",
    "if",
    "not",
    "exists",
    "only",
];

/// What is made on a table, whose schema is the one that changes.
const ON_A_TABLE: [&str; 4] = ["index", "trigger", "policy", "rule"];

/// What the statement may have changed; `None` unless it creates, alters or drops.
pub fn affected(statement: &str) -> Option<Affected> {
    let tokens: Vec<Token> = tokenize(statement)
        .into_iter()
        .filter(|token| !token.kind.is_trivia())
        // The lexer leaves these quotes of MySQL and SQL Server around a plain word. A name
        // of several words ends up unknown.
        .filter(|token| !["`", "[", "]"].contains(&token.text(statement)))
        .collect();
    let words: Vec<&str> = tokens.iter().map(|token| token.text(statement)).collect();
    let is = |index: usize, word: &str| {
        words
            .get(index)
            .is_some_and(|found| found.eq_ignore_ascii_case(word))
    };
    if !["create", "alter", "drop"].iter().any(|verb| is(0, verb)) {
        return None;
    }
    let listed = |list: &[&str], index: usize| list.iter().any(|word| is(index, word));
    let mut name = 1;
    while listed(&BEFORE_NAME, name) {
        name += 1;
    }
    if (1..name).any(|index| listed(&ON_A_TABLE, index))
        && let Some(on) = (name..words.len()).find(|index| is(*index, "on"))
    {
        name = on + 1;
        if is(name, "only") {
            name += 1;
        }
    }
    // Without a schema the name is looked up where the session says, which is not known here.
    if !is(name + 1, ".") {
        return Some(Affected::Unknown);
    }
    let names = (name..words.len()).filter(|index| {
        let moved_to = is(index.wrapping_sub(1), "schema") && is(index.wrapping_sub(2), "set");
        is(index + 1, ".") || moved_to
    });
    let mut schemas: Vec<String> = names
        .filter_map(|i| written(&tokens[i], words[i]))
        .collect();
    schemas.sort_unstable();
    schemas.dedup();
    Some(Affected::Schemas(schemas))
}

fn written(token: &Token, text: &str) -> Option<String> {
    match token.kind {
        TokenKind::Word => Some(text.to_owned()),
        TokenKind::QuotedIdent => unquote_ident(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qualified_object_changes_its_schema() {
        for (statement, schema) in [
            ("create table sales.t (id int)", "sales"),
            (
                "-- why\nCREATE TABLE IF NOT EXISTS Sales.t (id int)",
                "Sales",
            ),
            ("alter table only sales.t add x int", "sales"),
            (
                "drop view if exists \"My \"\"schema\"\"\".v",
                "My \"schema\"",
            ),
            ("create or replace view sales.v as select 1", "sales"),
            ("create unique index i on sales.t (id)", "sales"),
            ("create index concurrently i on only sales.t (id)", "sales"),
            ("drop index sales.i", "sales"),
            ("drop trigger n on sales.t", "sales"),
            (
                "create function sales.f() returns int language sql",
                "sales",
            ),
            ("create table `sales`.`t` (id int)", "sales"),
            ("drop table [sales].[t]", "sales"),
        ] {
            assert_eq!(
                affected(statement),
                Some(Affected::Schemas(vec![schema.to_owned()])),
                "{statement}"
            );
        }
    }

    #[test]
    fn every_schema_named_may_have_changed() {
        for statement in [
            "drop table a.t, b.t",
            "alter table a.t set schema b",
            "create table a.t (id int references b.t (id))",
        ] {
            assert_eq!(
                affected(statement),
                Some(Affected::Schemas(vec!["a".to_owned(), "b".to_owned()])),
                "{statement}"
            );
        }
    }

    #[test]
    fn without_a_schema_it_is_not_known() {
        for statement in [
            "create table t (id int references sales.t (id))",
            "create table t as select * from sales.t",
            "create index i on t (id)",
            "drop table t",
            "create schema sales",
            "create table [my sales].t (id int)",
            "drop database sales",
            "create",
        ] {
            assert_eq!(affected(statement), Some(Affected::Unknown), "{statement}");
        }
    }

    #[test]
    fn other_statements_change_none() {
        for statement in ["select 1", "insert into a.t values (1)", "", "commit"] {
            assert_eq!(affected(statement), None, "{statement}");
        }
    }
}
