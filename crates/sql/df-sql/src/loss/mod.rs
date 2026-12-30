//! What a statement takes away from whole objects: every row of a table changed or
//! deleted for want of a `where` of its own, a table emptied, or an object dropped. Read
//! from the tokens, so nothing inside a string, a comment or a subquery counts.

mod names;
#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;

use crate::Dialect;
use crate::lexer::TokenKind;
use crate::refactor::code::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    UpdateAll,
    /// Without a `where`, but no more rows than its `limit` or `top`.
    UpdateSome,
    DeleteAll,
    DeleteSome,
    Truncate,
    DropTable,
    DropSchema,
    DropDatabase,
    /// Any other kind of object, by its name.
    Drop(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    pub effect: Effect,
    /// The object's name as it is written, without quotes, after those that qualify it.
    path: Vec<String>,
    /// The object is a collection of documents, not a table of rows.
    documents: bool,
}

impl Loss {
    pub(crate) fn of_documents(effect: Effect, path: Vec<String>) -> Self {
        let documents = true;
        Self {
            effect,
            path,
            documents,
        }
    }

    /// The object's name, unqualified.
    pub fn object(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }

    pub fn is_drop(&self) -> bool {
        matches!(
            self.effect,
            Effect::DropTable | Effect::DropSchema | Effect::DropDatabase | Effect::Drop(_)
        )
    }

    /// Whether the object is dropped or emptied, and not only changed row by row.
    pub fn is_whole(&self) -> bool {
        self.is_drop() || self.effect == Effect::Truncate
    }
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (row, table) = match self.documents {
            true => ("document", "collection"),
            false => ("row", "table"),
        };
        let what = match self.effect {
            Effect::UpdateAll => format!("Update every {row} of"),
            Effect::UpdateSome => format!("Update arbitrary {row}s of"),
            Effect::DeleteAll | Effect::Truncate => format!("Delete every {row} of"),
            Effect::DeleteSome => format!("Delete arbitrary {row}s of"),
            Effect::DropTable => format!("Drop {table}"),
            Effect::DropSchema => "Drop schema".to_owned(),
            Effect::DropDatabase => "Drop database".to_owned(),
            Effect::Drop(kind) => return write!(f, "Drop {kind} {}", self.path.join(".")),
        };
        write!(f, "{what} {}", self.path.join("."))
    }
}

/// The objects without rows of their own that a `drop` can name.
const KINDS: [&str; 13] = [
    "view",
    "index",
    "sequence",
    "function",
    "procedure",
    "proc",
    "trigger",
    "type",
    "domain",
    "event",
    "extension",
    "role",
    "user",
];

/// What starts a statement where nothing has to separate it from the one before.
const STARTS: [&str; 9] = [
    "select", "insert", "update", "delete", "merge", "truncate", "drop", "exec", "execute",
];

/// What running `statement` takes away, in the order it is written.
pub fn losses(dialect: Dialect, statement: &str) -> Vec<Loss> {
    let (code, _) = Code::read_as(dialect, statement);
    if !runs_what_it_holds(&code) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut groups = vec![(0, code.len())];
    while let Some((start, end)) = groups.pop() {
        let mut level = Vec::new();
        let mut i = start;
        while i < end {
            level.push(i);
            if code.kind(i) == Some(TokenKind::OpenParen) {
                let close = code.closing(i);
                groups.push((i + 1, close));
                i = close;
            } else {
                i += 1;
            }
        }
        let in_parens = start > 0;
        for level in level.split(|&i| code.kind(i) == Some(TokenKind::Semicolon)) {
            let reader = Reader {
                code: &code,
                dialect,
                level,
                in_parens,
            };
            reader.read(&mut found);
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, loss)| loss).collect()
}

/// Whether the statements in the text run with it: not those in the body of a routine it
/// creates, nor what it only prepares or explains.
fn runs_what_it_holds(code: &Code<'_>) -> bool {
    if code.is_any(0, &["create", "alter"]) {
        const BODIES: [&str; 6] = ["function", "procedure", "proc", "trigger", "rule", "event"];
        const OTHERS: [&str; 6] = ["table", "view", "index", "schema", "database", "type"];
        // The first of them is the kind; a name that looks like one comes later.
        let kind = (1..code.len()).find(|&i| code.is_any(i, &BODIES) || code.is_any(i, &OTHERS));
        return !kind.is_some_and(|i| code.is_any(i, &BODIES));
    }
    if code.is_any(0, &["explain", "describe", "desc"]) {
        return (1..code.len()).any(|i| code.is_any(i, &["analyze", "analyse"]));
    }
    !code.is(0, "prepare")
}

/// The tokens of one statement that are in no parentheses of their own.
struct Reader<'a> {
    code: &'a Code<'a>,
    dialect: Dialect,
    level: &'a [usize],
    /// The whole statement is in parentheses, as that of a `with` is.
    in_parens: bool,
}

impl Reader<'_> {
    fn read(&self, found: &mut Vec<(usize, Loss)>) {
        let mut starts: Vec<_> = (0..self.level.len()).filter(|&n| self.starts(n)).collect();
        starts.push(self.level.len());
        for pair in starts.windows(2) {
            let at = self.level[pair[0]];
            let losses = self.losses_of(at, pair[0]..pair[1]);
            found.extend(losses.into_iter().map(|loss| (at, loss)));
        }
    }

    /// Whether a statement starts at the `n`th token of the level. SQL Server takes one
    /// after another with nothing in between, and any engine after a `with`.
    fn starts(&self, n: usize) -> bool {
        if n == 0 {
            return true;
        }
        let first = self.level[0];
        let leads = ["with", "explain", "describe", "desc", "analyze"];
        if self.dialect != Dialect::SqlServer && !self.code.is_any(first, &leads) {
            return false;
        }
        let (before, at) = (self.level[n - 1], self.level[n]);
        self.code.is_any(at, &STARTS) && !self.names_an_action(before, at)
    }

    /// Whether the word at `at` only says what something is about: `for update`,
    /// `then delete`, `on delete cascade`, `grant select, update`.
    fn names_an_action(&self, before: usize, at: usize) -> bool {
        const BEFORE: [&str; 9] = [
            "for", "then", "do", "after", "of", "as", "grant", "revoke", "deny",
        ];
        const AFTER: [&str; 4] = ["cascade", "restrict", "no", "set"];
        let code = self.code;
        code.is_any(before, &BEFORE)
            || code.is_symbol(before, ",")
            || code.is_symbol(before, ".")
            // `set nocount on` ends right before a statement.
            || (code.is(before, "on") && code.is_any(at + 1, &AFTER))
    }

    /// What the statement at token `at` takes away; `span` is its part of the level.
    fn losses_of(&self, at: usize, span: Range<usize>) -> Vec<Loss> {
        let code = self.code;
        let level = &self.level[span];
        if code.is_any(at, &["update", "delete"]) {
            self.without_where(at, level).into_iter().collect()
        } else if self.in_parens {
            Vec::new()
        } else if code.is(at, "truncate") {
            let names = at + 1 + usize::from(code.is(at + 1, "table"));
            self.whole(Effect::Truncate, names)
        } else if code.is(at, "drop") {
            self.dropped(at + 1)
        } else {
            Vec::new()
        }
    }

    fn dropped(&self, mut i: usize) -> Vec<Loss> {
        let code = self.code;
        i += usize::from(code.is_any(i, &["temporary", "materialized"]));
        let effect = if code.is_any(i, &["table", "tables"]) {
            Effect::DropTable
        } else if code.is(i, "schema") {
            Effect::DropSchema
        } else if code.is(i, "database") {
            Effect::DropDatabase
        } else if let Some(kind) = KINDS.into_iter().find(|kind| code.is(i, kind)) {
            Effect::Drop(kind)
        } else {
            return Vec::new();
        };
        i += 1;
        i += usize::from(code.is(i, "concurrently"));
        if code.is(i, "if") && code.is(i + 1, "exists") {
            i += 2;
        }
        self.whole(effect, i)
    }

    fn whole(&self, effect: Effect, names: usize) -> Vec<Loss> {
        let paths = names::list(self.code, names).into_iter();
        let documents = false;
        paths
            .map(|path| Loss {
                effect,
                path,
                documents,
            })
            .collect()
    }

    /// The update or delete at `at`, unless it has a `where` of its own.
    fn without_where(&self, at: usize, level: &[usize]) -> Option<Loss> {
        let code = self.code;
        let has = |word| level.iter().any(|&i| code.is(i, word));
        let updates = code.is(at, "update");
        // Both words can also be a column's name.
        let is_statement = if updates {
            has("set") && !code.is(at + 1, "statistics")
        } else {
            has("from") || self.dialect == Dialect::SqlServer
        };
        if !is_statement || has("where") {
            return None;
        }
        let limited = has("limit") || code.is(at + 1, "top");
        let effect = match (updates, limited) {
            (true, false) => Effect::UpdateAll,
            (true, true) => Effect::UpdateSome,
            (false, false) => Effect::DeleteAll,
            (false, true) => Effect::DeleteSome,
        };
        let path = names::target(code, at + 1)?;
        let named_in_from = matches!(self.dialect, Dialect::MySql | Dialect::SqlServer);
        let path = named_in_from
            .then(|| names::aliased(code, level, &path))
            .flatten()
            .unwrap_or(path);
        Some(Loss {
            effect,
            path,
            documents: false,
        })
    }
}
