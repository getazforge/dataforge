//! Which words and commas start a line: the major clauses of a query, and what the style
//! breaks inside them.

use super::Piece;
use super::style::{ColumnBreaks, Style};
use crate::lexer::TokenKind;

/// What a query is at.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Clause {
    SelectList,
    /// `where`, `having` or the `on` of a join.
    Condition,
    #[default]
    Other,
}

/// The text at one depth of parentheses.
#[derive(Clone, Copy, Default)]
struct Level {
    /// Whether it is a query. Elsewhere words such as `from` belong to an expression
    /// (`extract(epoch from x)`) and stay inline.
    is_query: bool,
    clause: Clause,
    /// The `case` expressions open.
    cases: usize,
    /// The next `and` belongs to a `between`.
    between: bool,
    /// The last token was a comma of the `select` list.
    after_comma: bool,
}

const STATEMENT: Level = Level {
    is_query: true,
    clause: Clause::Other,
    cases: 0,
    between: false,
    after_comma: false,
};

/// Where a token goes when it starts a line, in levels of indentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub breaks: bool,
    pub level: usize,
}

pub(super) struct Clauses<'s> {
    style: &'s Style,
    statement: Level,
    parens: Vec<Level>,
}

impl<'s> Clauses<'s> {
    pub(super) fn new(style: &'s Style) -> Self {
        Self {
            style,
            statement: STATEMENT,
            parens: Vec::new(),
        }
    }

    /// Follows the text up to `pieces[i]` and says whether it starts a line, and how far
    /// in it would.
    pub(super) fn track(&mut self, pieces: &[Piece], i: usize) -> Place {
        let queries = self.parens.iter().filter(|level| level.is_query).count();
        let depth = if self.style.indent_subqueries {
            queries
        } else {
            0
        };
        let column_breaks = self.style.column_breaks;
        let level = self.parens.last_mut().unwrap_or(&mut self.statement);
        let in_list = level.clause == Clause::SelectList;
        let next_column = level.after_comma && column_breaks == ColumnBreaks::AfterComma;
        if pieces[i].kind == TokenKind::Comment {
            // It stays where it was written, over the column it may introduce.
            return Place {
                breaks: false,
                level: depth + usize::from(next_column),
            };
        }
        level.after_comma = in_list && pieces[i].text == ",";
        let leads = level.after_comma && column_breaks == ColumnBreaks::BeforeComma;
        let mut starts_clause = false;
        let mut condition = false;
        match pieces[i].kind {
            TokenKind::Word if level.is_query && !follows_dot(pieces, i) => {
                starts_clause = starts_clause_at(pieces, i);
                condition = level.pass(&pieces[i], starts_clause) && self.style.break_conditions;
            }
            TokenKind::OpenParen => {
                let first = following(pieces, i).next();
                self.parens.push(Level {
                    is_query: first.is_some_and(|p| p.is("select") || p.is("with")),
                    ..Level::default()
                });
            }
            TokenKind::CloseParen => {
                self.parens.pop();
            }
            TokenKind::Semicolon => {
                self.parens.clear();
                self.statement = STATEMENT;
            }
            _ => {}
        }
        let inside = !starts_clause && (next_column || leads || condition);
        Place {
            breaks: starts_clause || inside,
            level: depth + usize::from(inside),
        }
    }
}

impl Level {
    /// Goes past a word of the query. Answers whether it joins two conditions.
    fn pass(&mut self, word: &Piece, starts_clause: bool) -> bool {
        if starts_clause {
            let is_condition = ["where", "having"].iter().any(|w| word.is(w));
            self.clause = match word {
                word if word.is("select") => Clause::SelectList,
                _ if is_condition => Clause::Condition,
                _ => Clause::Other,
            };
            (self.cases, self.between) = (0, false);
            return false;
        }
        if word.is("on") && self.clause == Clause::Other {
            self.clause = Clause::Condition;
        } else if word.is("case") {
            self.cases += 1;
        } else if word.is("end") {
            self.cases = self.cases.saturating_sub(1);
        } else if word.is("between") {
            self.between = true;
        } else if word.is("and") && std::mem::take(&mut self.between) {
            return false;
        } else if word.is("and") || word.is("or") {
            return self.clause == Clause::Condition && self.cases == 0;
        }
        false
    }
}

fn follows_dot(pieces: &[Piece], i: usize) -> bool {
    preceding(pieces, i).is_some_and(|p| p.text == ".")
}

fn starts_clause_at(pieces: &[Piece], i: usize) -> bool {
    let word = pieces[i].text.to_ascii_lowercase();
    let previous = preceding(pieces, i);
    let after = |words: &[&str]| previous.is_some_and(|p| words.iter().any(|w| p.is(w)));
    match word.as_str() {
        "where" | "having" | "limit" => true,
        // `grant select`, `for select` and `grant insert, select` name a privilege.
        "select" => !after(&["grant", "revoke", "for", ","]),
        // `delete from` is one clause and `is distinct from` an operator.
        "from" => !after(&["delete", "distinct"]),
        "group" | "order" => following(pieces, i).next().is_some_and(|p| p.is("by")),
        "join" | "inner" | "left" | "right" | "full" | "cross" | "natural" => {
            !after(&[
                "inner", "left", "right", "full", "cross", "natural", "outer",
            ]) && (word == "join" || leads_to_join(pieces, i))
        }
        _ => false,
    }
}

/// `left outer join` is a join; `left(name, 1)` is a function call.
fn leads_to_join(pieces: &[Piece], i: usize) -> bool {
    following(pieces, i)
        .find(|p| {
            !["inner", "left", "right", "full", "outer"]
                .iter()
                .any(|w| p.is(w))
        })
        .is_some_and(|p| p.is("join"))
}

/// The token before `pieces[i]`, comments aside.
fn preceding<'p, 'a>(pieces: &'p [Piece<'a>], i: usize) -> Option<&'p Piece<'a>> {
    pieces[..i]
        .iter()
        .rev()
        .find(|p| p.kind != TokenKind::Comment)
}

/// The tokens after `pieces[i]`, comments aside.
fn following<'p, 'a>(pieces: &'p [Piece<'a>], i: usize) -> impl Iterator<Item = &'p Piece<'a>> {
    pieces[i + 1..]
        .iter()
        .filter(|p| p.kind != TokenKind::Comment)
}
