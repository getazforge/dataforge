//! Finds the tables a SQL text names and their aliases, for marking the ones that do not
//! exist and for completion. It reads tokens, not a syntax tree, so it works on
//! half-typed text, and when it cannot tell that a name is a table it leaves the name out.

use std::ops::Range;

use crate::lexer::{Token, TokenKind, tokenize};
use crate::{quote, statement_at};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableReference {
    pub schema: Option<NamePart>,
    pub table: NamePart,
    pub alias: Option<NamePart>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamePart {
    /// The name as the catalog stores it: unquoted, or folded to lower case.
    pub name: String,
    /// Byte range in the source, quotes included.
    pub span: Range<usize>,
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

/// Unreserved words that can follow a table name, so they are not its alias.
const CLAUSES_AFTER_TABLE: &[&str] = &["set", "overriding"];

/// The names after `from`, `join`, `update`, `insert into` and `merge into`, in order.
pub fn table_references(sql: &str) -> Vec<TableReference> {
    let words = Words::new(sql);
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
        found.extend(reference.map(|(mut reference, end)| {
            reference.alias = words.alias_at(end);
            reference
        }));
    }
    found
}

/// The join being written when `caret`, a byte offset, comes after `join` and a space.
pub fn join_site(sql: &str, caret: usize) -> Option<JoinSite> {
    let words = Words::new(sql);
    let join = words.spaced_word_before(caret, "join")?;
    let statement = statement_at(sql, words.tokens[join].span.start)?;
    let in_statement = Words::new(statement.text);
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
pub fn from_site(sql: &str, caret: usize) -> bool {
    let words = Words::new(sql);
    words
        .spaced_word_before(caret, "from")
        .is_some_and(|from| words.belongs_to_query(from))
}

/// The word before the dot when `caret`, a byte offset, sits right after `<word>.`: an
/// alias or a table name whose columns are being typed.
pub fn qualifier_at(sql: &str, caret: usize) -> Option<NamePart> {
    let words = Words::new(sql);
    let dot = words
        .tokens
        .iter()
        .position(|token| token.span.end == caret && token.text(sql) == ".")?;
    words
        .part(dot.checked_sub(1)?)
        .filter(|word| word.span.end == words.tokens[dot].span.start)
}

/// The significant tokens of a text.
struct Words<'a> {
    source: &'a str,
    tokens: Vec<Token>,
}

impl<'a> Words<'a> {
    fn new(source: &'a str) -> Self {
        let mut tokens = tokenize(source);
        tokens.retain(|token| !token.kind.is_trivia());
        Self { source, tokens }
    }

    /// The bare word at `at`, lower-cased.
    fn keyword(&self, at: usize) -> Option<String> {
        self.tokens
            .get(at)
            .filter(|t| t.kind == TokenKind::Word)
            .map(|t| t.text(self.source).to_ascii_lowercase())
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

    /// The index of `word` when only whitespace, at least some, separates it from `caret`.
    fn spaced_word_before(&self, caret: usize, word: &str) -> Option<usize> {
        let at = self.tokens.iter().rposition(|t| t.span.end < caret)?;
        let spaced = tokenize(self.source).iter().any(|token| {
            token.kind == TokenKind::Whitespace
                && token.span.start < caret
                && caret <= token.span.end
        });
        (spaced && self.is(Some(at), &[word])).then_some(at)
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
        if self.keyword(at).is_some_and(|w| quote::is_keyword(&w)) {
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
        let is_clause = self.keyword(at).is_some_and(|word| {
            quote::is_keyword(&word) || CLAUSES_AFTER_TABLE.contains(&word.as_str())
        });
        if is_clause { None } else { self.part(at) }
    }

    fn part(&self, at: usize) -> Option<NamePart> {
        let token = self.tokens.get(at)?;
        let text = token.text(self.source);
        let name = match token.kind {
            TokenKind::Word => text.to_ascii_lowercase(),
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
mod tests {
    use super::*;

    /// Each reference as `schema.table`, with the text its spans cover.
    fn read(sql: &str) -> Vec<(String, String)> {
        table_references(sql)
            .into_iter()
            .map(|r| {
                let parts: Vec<&NamePart> = r.schema.iter().chain([&r.table]).collect();
                let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
                let texts: Vec<&str> = parts.iter().map(|p| &sql[p.span.clone()]).collect();
                (names.join("."), texts.join("."))
            })
            .collect()
    }

    fn names(sql: &str) -> Vec<String> {
        read(sql).into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn finds_the_tables_a_join_can_refer_to() {
        // `|` marks the caret; `None` when no join is being written there.
        let cases: &[(&str, Option<&str>)] = &[
            ("select * from s.a a join |", Some("s.a")),
            ("select * from s.a LEFT OUTER JOIN |", Some("s.a")),
            (
                "select * from s.a join s.b on a.x = b.x inner join |",
                Some("s.a s.b"),
            ),
            (
                "select * from s.a join s.b using (x) join |",
                Some("s.a s.b"),
            ),
            ("select * from s.z, s.a join |", Some("s.a")),
            ("select * from (select * from s.z) q join |", Some("")),
            (
                "select * from s.z where x in (select y from s.a join |)",
                Some("s.a"),
            ),
            (
                "select * from s.a join s.b on a.x is distinct from b.x join |",
                Some("s.a s.b"),
            ),
            ("delete from s.z using s.a join |", Some("s.a")),
            ("select * from s.z; select * from s.a join |", Some("s.a")),
            ("select * from s.a join| ", None),
            ("select * from s.a join s.b |", None),
            ("select * from s.a join -- |", None),
            ("select * from s.a |", None),
        ];
        for (marked, expected) in cases {
            let caret = marked.find('|').expect("every case marks its caret");
            let text = marked.replacen('|', "", 1);
            let tables = join_site(&text, caret).map(|site| {
                site.tables
                    .iter()
                    .filter_map(|r| Some(format!("{}.{}", r.schema.as_ref()?.name, r.table.name)))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            assert_eq!(tables.as_deref(), *expected, "{marked}");
        }
    }

    #[test]
    fn tells_when_the_first_table_of_a_from_is_being_typed() {
        // `|` marks the caret.
        let cases = [
            ("select * from |", true),
            ("SELECT count(*) FROM\n|", true),
            ("delete from |", true),
            ("select (select 1), x from |", true),
            ("select * from s.a where x in (select y from |)", true),
            ("select * from| ", false),
            ("select * from s.a |", false),
            ("select * from -- |", false),
            ("select extract(year from |", false),
            ("select a is distinct from |", false),
            ("copy s.t from |", false),
            ("select 1; copy s.t from |", false),
        ];
        for (marked, expected) in cases {
            let caret = marked.find('|').expect("every case marks its caret");
            let sql = marked.replacen('|', "", 1);
            assert_eq!(from_site(&sql, caret), expected, "{marked}");
        }
    }

    #[test]
    fn a_join_site_lists_the_names_in_use_and_whether_on_is_allowed() {
        let sql = "select c.id from s.a o, (select 1) as \"Q\" cross join ";
        let site = join_site(sql, sql.len()).expect("a join is being written");
        assert!(!site.takes_on);
        assert!(site.names_in_use.contains(&"o".to_string()));
        assert!(site.names_in_use.contains(&"Q".to_string()));
        assert!(!site.names_in_use.contains(&"c".to_string()));
        let sql = "select * from s.a natural left outer join ";
        assert!(join_site(sql, sql.len()).is_some_and(|site| !site.takes_on));
    }

    #[test]
    fn reads_the_names_and_their_ranges() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            (
                "select * from catalog.categories;",
                &[("catalog.categories", "catalog.categories")],
            ),
            ("SELECT * FROM Categories", &[("categories", "Categories")]),
            (
                "select * from \"Sales\".\"a \"\"b\"\"\"",
                &[("Sales.a \"b\"", "\"Sales\".\"a \"\"b\"\"\"")],
            ),
            (
                "select * from catalog . /* c */ users",
                &[("catalog.users", "catalog.users")],
            ),
        ];
        for (sql, expected) in cases {
            let expected: Vec<(String, String)> = expected
                .iter()
                .map(|(name, text)| (name.to_string(), text.to_string()))
                .collect();
            assert_eq!(read(sql), expected, "{sql}");
        }
    }

    #[test]
    fn finds_every_table_and_nothing_else() {
        let cases: &[(&str, &[&str])] = &[
            (
                "select o.id from sales.orders as o left join sales.items i on i.order_id = o.id",
                &["sales.orders", "sales.items"],
            ),
            ("insert into s.t (a) values (1)", &["s.t"]),
            (
                "merge into s.t using s.u on true when matched then update set a = 1",
                &["s.t"],
            ),
            ("update only s.t set a = 1", &["s.t"]),
            ("delete from s.t where a = 1", &["s.t"]),
            (
                "with x as (select 1 from s.a) update s.b set c = 1 from s.d",
                &["s.a", "s.b"],
            ),
            ("explain analyze update s.t set a = 1", &["s.t"]),
            (
                "select (select max(a) from s.t), 1 from s.u",
                &["s.t", "s.u"],
            ),
            // Not tables.
            ("select 1 -- from s.t\n/* join s.u */", &[]),
            ("select 'from s.t', $$ join s.u $$", &[]),
            (
                "select extract(year from o.at), trim(both from o.name)",
                &[],
            ),
            ("select a is distinct from b.c", &[]),
            ("select * from s.f(1) join lateral g() on true", &[]),
            ("select * into s.copy", &[]),
            ("select 1 for update of t", &[]),
            (
                "insert into s.t values (1) on conflict do update set a = 1",
                &["s.t"],
            ),
            (
                "create table s.t (a int references s.u on update cascade)",
                &[],
            ),
            ("copy s.t from stdin", &[]),
            ("select * from db.s.t", &[]),
            // Several statements in one text.
            (
                "select * from s.a; copy s.b from stdin; select * from s.c",
                &["s.a", "s.c"],
            ),
        ];
        for (sql, expected) in cases {
            assert_eq!(names(sql), *expected, "{sql}");
        }
    }

    #[test]
    fn keeps_the_alias_of_each_table() {
        let cases: &[(&str, &[Option<&str>])] = &[
            ("select c. from catalog.categories c", &[Some("c")]),
            ("select * from catalog.categories AS C", &[Some("C")]),
            (
                "select * from s.t \"The T\" where 1 = 1",
                &[Some("\"The T\"")],
            ),
            ("select * from s.t as \"x\", s.u", &[Some("\"x\"")]),
            (
                "select * from s.t a left join s.u on a.id = 1",
                &[Some("a"), None],
            ),
            ("update s.t set a = 1", &[None]),
            ("update s.t x set a = 1", &[Some("x")]),
            ("insert into s.t as x (a) values (1)", &[Some("x")]),
            (
                "insert into s.t overriding system value values (1)",
                &[None],
            ),
            ("select * from s.t where a = 1", &[None]),
            ("select * from s.t as", &[None]),
            ("select * from s.t \"open", &[None]),
        ];
        for (sql, expected) in cases {
            let aliases: Vec<Option<&str>> = table_references(sql)
                .into_iter()
                .map(|r| r.alias.map(|alias| &sql[alias.span]))
                .collect();
            assert_eq!(aliases, *expected, "{sql}");
        }
    }

    #[test]
    fn tells_the_word_before_the_dot_at_the_caret() {
        // `|` marks the caret.
        let cases = [
            ("select c.| from catalog.categories c", Some("c")),
            ("select * from t where T.|", Some("t")),
            ("select \"My T\".|", Some("My T")),
            ("select catalog.categories.|", Some("categories")),
            ("select c|. from t c", None),
            ("select c.na|me from t c", None),
            ("select c. |from t c", None),
            ("select c .| from t c", None),
            ("select c|", None),
            ("select .|", None),
            ("select 1.|", None),
            ("select 'c.|'", None),
            ("select 1 -- c.|", None),
            ("|", None),
        ];
        for (marked, expected) in cases {
            let caret = marked.find('|').expect("every case marks its caret");
            let sql = marked.replacen('|', "", 1);
            let name = qualifier_at(&sql, caret).map(|part| part.name);
            assert_eq!(name.as_deref(), expected, "{marked}");
        }
    }

    #[test]
    fn half_typed_text_names_nothing() {
        for sql in [
            "select * from ",
            "select * from\nwhere a = 1",
            "select * from catalog.",
            "select * from catalog.;",
            "select * from \"",
            "select * from \"cat",
            "select * from catalog.\"a\"\"",
            "select * from (",
            "insert into",
            "update",
            ")) select * from 'x",
        ] {
            assert_eq!(names(sql), Vec::<String>::new(), "{sql}");
        }
    }
}
