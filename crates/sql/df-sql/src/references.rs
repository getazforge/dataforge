//! Finds the tables a SQL text names and their aliases, for marking the ones that do not
//! exist and for completion. It reads tokens, not a syntax tree, so it works on
//! half-typed text, and when it cannot tell that a name is a table it leaves the name out.

mod column_site;
mod sites;

use std::ops::Range;

use crate::keywords::is_plain_keyword;
use crate::lexer::{Token, TokenKind, tokenize_as};
use crate::{Dialect, quote, statement_at_as};

pub use self::column_site::{column_site, expression_site};
pub use self::sites::{WriteSite, call_site, insert_columns_site, write_site};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableReference {
    pub schema: Option<NamePart>,
    pub table: NamePart,
    pub alias: Option<NamePart>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamePart {
    /// The name without its quotes. PostgreSQL's bare names are folded to lower case, as its
    /// catalog stores them; those of other dialects stay as written, for the server's
    /// settings say whether case matters.
    pub name: String,
    /// Byte range in the source, quotes included.
    pub span: Range<usize>,
}

/// A name as a caret finds it, with the word before its dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QualifiedName {
    pub qualifier: Option<NamePart>,
    pub name: NamePart,
    /// How many parts the whole name has, on both sides of `name`. `db..t` has three.
    pub parts: usize,
}

/// Where a table can be typed after `join`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinSite {
    /// The tables the join's `on` condition can name, in the order written.
    pub tables: Vec<TableReference>,
    /// Every name the statement uses on its own (aliases, tables, columns), which a new
    /// alias must avoid.
    pub names_in_use: Vec<String>,
    /// `false` after `cross join` and `natural join`, which do not allow `on`.
    pub takes_on: bool,
}

/// Words that can follow a table name and that [`Words::is_reserved`] does not know, so they
/// are not its alias.
fn clauses_after_table(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Postgres | Dialect::Sqlite => &["set", "overriding"],
        Dialect::MySql => &["for", "lock", "partition", "window"],
        Dialect::SqlServer => &["for", "option", "tablesample"],
    }
}

/// [`table_references_as`] for PostgreSQL.
pub fn table_references(sql: &str) -> Vec<TableReference> {
    table_references_as(Dialect::Postgres, sql)
}

/// The names after `from`, `join`, `update`, `insert into` and `merge into`, in order.
pub fn table_references_as(dialect: Dialect, sql: &str) -> Vec<TableReference> {
    let words = Words::new(dialect, sql);
    let mut found = Vec::new();
    // One flag per open parenthesis: whether a `select` or `delete` appeared at that
    // depth. Without one, `from` belongs to a function, as in `extract(year from x)`.
    let mut queries = vec![false];
    for (at, token) in words.tokens.iter().enumerate() {
        match token.kind {
            TokenKind::OpenParen => queries.push(false),
            TokenKind::CloseParen if queries.len() > 1 => {
                queries.pop();
            }
            TokenKind::Semicolon => queries = vec![false],
            _ => {}
        }
        let in_query = queries.last() == Some(&true);
        let before = at.checked_sub(1);
        let reference = match words.keyword(at).as_deref() {
            Some("select" | "delete") => {
                if let Some(flag) = queries.last_mut() {
                    *flag = true;
                }
                None
            }
            // `is distinct from` compares two values.
            Some("from") if in_query && !words.is(before, &["distinct"]) => words.source_at(at + 1),
            Some("join") => words.source_at(at + 1),
            // `select ... into` names a table that does not exist yet.
            Some("into") if words.is(before, &["insert", "merge"]) => words.name_at(at + 1),
            Some("update") if words.starts_statement(at) => words.name_at(at + 1),
            _ => None,
        };
        // `from a, b` names both.
        let listed = words.is(Some(at), &["from", "join"]);
        let mut next = reference;
        while let Some((mut reference, end)) = next.take() {
            reference.alias = words.alias_at(end);
            let after = end
                + usize::from(words.is(Some(end), &["as"]))
                + usize::from(reference.alias.is_some());
            if listed && words.symbol(after, ",") {
                next = words.source_at(after + 1);
            }
            found.push(reference);
        }
    }
    found
}

/// The join being written when `caret`, a byte offset, comes after `join` and a space.
pub fn join_site(dialect: Dialect, sql: &str, caret: usize) -> Option<JoinSite> {
    let words = Words::new(dialect, sql);
    let join = words.spaced_word_before(caret, &["join"])?;
    let statement = statement_at_as(dialect, sql, words.tokens[join].span.start)?;
    let in_statement = Words::new(dialect, statement.text);
    let names_in_use = (0..in_statement.tokens.len())
        .filter(|at| !in_statement.symbol(at + 1, "."))
        .filter_map(|at| in_statement.part(at))
        .map(|part| part.name)
        .collect();
    // `natural left outer join` has the word three places back.
    let takes_on =
        !(join.saturating_sub(3)..join).any(|at| words.is(Some(at), &["cross", "natural"]));
    Some(JoinSite {
        tables: words.tables_joined_at(join),
        names_in_use,
        takes_on,
    })
}

/// Whether `caret`, a byte offset, comes after the `from` of a query and a space, where
/// its first table is typed.
pub fn from_site(dialect: Dialect, sql: &str, caret: usize) -> bool {
    let words = Words::new(dialect, sql);
    words
        .spaced_word_before(caret, &["from"])
        .is_some_and(|from| words.belongs_to_query(from))
}

/// The word before the dot when `caret`, a byte offset, sits right after `<word>.`: an
/// alias or a table name whose columns are being typed.
pub fn qualifier_at(dialect: Dialect, sql: &str, caret: usize) -> Option<NamePart> {
    let words = Words::new(dialect, sql);
    let dot = words
        .tokens
        .iter()
        .position(|token| token.span.end == caret && token.text(sql) == ".")?;
    words
        .part(dot.checked_sub(1)?)
        .filter(|word| word.span.end == words.tokens[dot].span.start)
}

/// The name that `offset`, a byte offset, is in or beside. A keyword is not one, unless
/// it follows a dot.
pub fn name_at(dialect: Dialect, sql: &str, offset: usize) -> Option<QualifiedName> {
    let words = Words::new(dialect, sql);
    let touches = |token: &Token| token.span.start <= offset && offset <= token.span.end;
    let (at, name) = (0..words.tokens.len())
        .filter(|at| touches(&words.tokens[*at]))
        .find_map(|at| Some((at, words.part(at)?)))?;
    words.qualified(at, name)
}

/// The names before a parenthesis, in order: the functions and procedures `sql` calls,
/// among others such as the table of an `insert into t (...)`.
pub fn calls(sql: &str) -> Vec<QualifiedName> {
    let words = Words::new(Dialect::Postgres, sql);
    let opens = |at: usize| words.tokens.get(at).map(|token| token.kind);
    (0..words.tokens.len())
        .filter(|at| opens(at + 1) == Some(TokenKind::OpenParen))
        .filter_map(|at| words.qualified(at, words.part(at)?))
        .collect()
}

/// What `sql` does, for a statement that creates a routine: the body of one written as a
/// `$tag$` string, and `sql` itself otherwise.
pub fn routine_body(sql: &str) -> &str {
    let body = tokenize_as(Dialect::Postgres, sql)
        .into_iter()
        .filter(|token| token.kind == TokenKind::String)
        .map(|token| token.text(sql))
        .find_map(|text| {
            let (tag, rest) = text.strip_prefix('$')?.split_once('$')?;
            rest.strip_suffix(&format!("${tag}$"))
        });
    body.unwrap_or(sql)
}

/// The significant tokens of a text.
struct Words<'a> {
    dialect: Dialect,
    source: &'a str,
    tokens: Vec<Token>,
}

impl<'a> Words<'a> {
    fn new(dialect: Dialect, source: &'a str) -> Self {
        let mut tokens = tokenize_as(dialect, source);
        tokens.retain(|token| !token.kind.is_trivia());
        Self {
            dialect,
            source,
            tokens,
        }
    }

    /// The bare word at `at`, lower-cased.
    fn keyword(&self, at: usize) -> Option<String> {
        self.tokens
            .get(at)
            .filter(|t| t.kind == TokenKind::Word)
            .map(|t| t.text(self.source).to_ascii_lowercase())
    }

    /// Whether the bare word at `at` cannot be a name.
    fn is_reserved(&self, at: usize) -> bool {
        self.keyword(at).is_some_and(|word| match self.dialect {
            Dialect::Postgres => quote::is_keyword(&word),
            dialect => is_plain_keyword(dialect, &word),
        })
    }

    /// `name`, which is at `at`, with the word before its dot. `None` for a keyword.
    fn qualified(&self, at: usize, name: NamePart) -> Option<QualifiedName> {
        let qualified = at > 0 && self.symbol(at - 1, ".");
        if !qualified && self.is_reserved(at) {
            return None;
        }
        let qualifier = (qualified && at > 1).then(|| self.part(at - 2)).flatten();
        Some(QualifiedName {
            qualifier,
            name,
            parts: self.dots_around(at) + 1,
        })
    }

    /// The dots of the whole name that the word at `at` is a part of.
    fn dots_around(&self, at: usize) -> usize {
        let dot = |at: usize| self.symbol(at, ".");
        let fits = |at: usize| dot(at) || self.part(at).is_some();
        let joined = |left: &usize| (dot(*left) || dot(left + 1)) && fits(*left) && fits(left + 1);
        let before = (0..at).rev().take_while(joined).filter(|left| dot(*left));
        let after = (at..self.tokens.len())
            .take_while(joined)
            .filter(|left| dot(left + 1));
        before.count() + after.count()
    }

    fn is(&self, at: Option<usize>, words: &[&str]) -> bool {
        at.and_then(|at| self.keyword(at))
            .is_some_and(|word| words.contains(&word.as_str()))
    }

    fn symbol(&self, at: usize, symbol: &str) -> bool {
        self.tokens
            .get(at)
            .is_some_and(|t| t.text(self.source) == symbol)
    }

    /// The index of one of `words` when only whitespace, at least some, separates it from
    /// `caret`.
    fn spaced_word_before(&self, caret: usize, words: &[&str]) -> Option<usize> {
        let at = self.tokens.iter().rposition(|t| t.span.end < caret)?;
        let spaced = tokenize_as(self.dialect, self.source).iter().any(|token| {
            token.kind == TokenKind::Whitespace
                && token.span.start < caret
                && caret <= token.span.end
        });
        (spaced && self.is(Some(at), words)).then_some(at)
    }

    /// Whether the `from` at `from` is a clause of a `select` or `delete`, not part of
    /// `extract(year from x)` or `is distinct from`.
    fn belongs_to_query(&self, from: usize) -> bool {
        if self.is(from.checked_sub(1), &["distinct"]) {
            return false;
        }
        let mut depth = 0;
        for at in (0..from).rev() {
            match self.tokens[at].kind {
                TokenKind::CloseParen => depth += 1,
                TokenKind::OpenParen if depth > 0 => depth -= 1,
                TokenKind::OpenParen | TokenKind::Semicolon => break,
                _ if depth == 0 && self.is(Some(at), &["select", "delete"]) => return true,
                _ => {}
            }
        }
        false
    }

    /// Whether the word at `at` begins a statement, which tells `update t` apart from
    /// `for update`, `do update` and `on update cascade`.
    fn starts_statement(&self, at: usize) -> bool {
        let Some(before) = at.checked_sub(1) else {
            return true;
        };
        matches!(
            self.tokens[before].kind,
            TokenKind::Semicolon | TokenKind::OpenParen | TokenKind::CloseParen
        ) || self.is(Some(before), &["explain", "analyze", "verbose"])
    }

    /// The tables of the `from` item that the `join` at `join` extends. It reads back to
    /// `from`, or to a comma: `join` binds tighter, so earlier items are out of reach.
    fn tables_joined_at(&self, join: usize) -> Vec<TableReference> {
        let mut tables = Vec::new();
        let mut depth = 0;
        for at in (0..join).rev() {
            match self.tokens[at].kind {
                TokenKind::CloseParen => depth += 1,
                TokenKind::OpenParen if depth > 0 => depth -= 1,
                TokenKind::OpenParen | TokenKind::Semicolon => break,
                _ if depth > 0 => {}
                _ => {
                    let first = self.symbol(at, ",")
                        || (self.is(Some(at), &["from"])
                            && !self.is(at.checked_sub(1), &["distinct"]))
                        // `delete ... using t`, not `join t using (id)`.
                        || (self.is(Some(at), &["using"]) && !self.symbol(at + 1, "("));
                    if first || self.is(Some(at), &["join"]) {
                        tables.extend(self.source_at(at + 1).map(|(mut reference, end)| {
                            reference.alias = self.alias_at(end);
                            reference
                        }));
                    }
                    if first {
                        break;
                    }
                }
            }
        }
        tables.reverse();
        tables
    }

    /// A table in a `from` or `join`, where a name before `(` is a function call.
    fn source_at(&self, at: usize) -> Option<(TableReference, usize)> {
        self.name_at(at).filter(|(_, end)| !self.symbol(*end, "("))
    }

    /// `[only] [schema.]table` starting at `at`, with the index of the token after it.
    fn name_at(&self, mut at: usize) -> Option<(TableReference, usize)> {
        while self.is(Some(at), &["only", "lateral"]) {
            at += 1;
        }
        // A reserved word here is the next clause of a half-typed statement.
        if self.is_reserved(at) {
            return None;
        }
        let first = self.part(at)?;
        if !self.symbol(at + 1, ".") {
            let reference = TableReference {
                schema: None,
                table: first,
                alias: None,
            };
            return Some((reference, at + 1));
        }
        let table = self.part(at + 2)?;
        // Three parts name a database too, which this does not resolve.
        if self.symbol(at + 3, ".") {
            return None;
        }
        let reference = TableReference {
            schema: Some(first),
            table,
            alias: None,
        };
        Some((reference, at + 3))
    }

    /// `[as] alias` starting at `at`, the token after a table name.
    fn alias_at(&self, mut at: usize) -> Option<NamePart> {
        if self.is(Some(at), &["as"]) {
            at += 1;
        }
        let is_clause =
            self.is_reserved(at) || self.is(Some(at), clauses_after_table(self.dialect));
        if is_clause { None } else { self.part(at) }
    }

    fn part(&self, at: usize) -> Option<NamePart> {
        let token = self.tokens.get(at)?;
        let text = token.text(self.source);
        let name = match token.kind {
            TokenKind::Word if self.dialect == Dialect::Postgres => text.to_ascii_lowercase(),
            TokenKind::Word => text.to_owned(),
            TokenKind::QuotedIdent => quote::unquote_ident(text)?,
            _ => return None,
        };
        Some(NamePart {
            name,
            span: token.span.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
