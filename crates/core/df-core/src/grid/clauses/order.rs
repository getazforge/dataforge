//! An ORDER BY read back into the columns it names, and changed one column at a time.

use std::ops::Range;

use df_driver_api::Engine;
use df_sql::Code;
use df_sql::lexer::TokenKind;

use super::{closed, read};
use crate::grid::quoting::quote_for;
use crate::schema::dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

/// An ORDER BY as typed, and what could be read of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    engine: Engine,
    text: String,
    /// `None` when the text cannot be read to its end.
    terms: Option<Vec<Term>>,
}

/// What stands between two commas.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    span: Range<usize>,
    /// `None` for anything but a column, such as `lower(name)`.
    column: Option<ColumnTerm>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ColumnTerm {
    /// Without quotes, and as the server reads it.
    name: String,
    /// Where the name ends in the text.
    end: usize,
    /// Where the text has `asc` or `desc`.
    keyword: Option<Range<usize>>,
    direction: Direction,
}

impl Order {
    /// `None` for an engine without SQL.
    pub fn read(engine: Engine, text: &str) -> Option<Self> {
        dialect::of(engine).ok()?;
        let closed = closed(text);
        let terms = read(engine, &closed).and_then(|code| terms(engine, &code));
        Some(Self {
            engine,
            text: text.to_owned(),
            terms,
        })
    }

    /// As typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// How many terms there are, columns or not.
    pub fn len(&self) -> usize {
        self.terms().len()
    }

    /// The direction of `column`, and its place in the order from 1.
    pub fn of(&self, column: &str) -> Option<(usize, Direction)> {
        let (at, column) = self.find(column)?;
        Some((at + 1, column.direction))
    }

    /// What a click on `column` asks for: ascending, descending, then none. The click
    /// orders by it alone, or with `add` along with the rest.
    pub fn next(&self, column: &str, add: bool) -> Option<Direction> {
        let current = self.of(column).filter(|_| add || self.len() == 1);
        match current {
            None => Some(Direction::Ascending),
            Some((_, Direction::Ascending)) => Some(Direction::Descending),
            Some((_, Direction::Descending)) => None,
        }
    }

    /// The text that orders by `column` alone.
    pub fn only(&self, column: &str, direction: Option<Direction>) -> String {
        if self.len() == 1
            && self.find(column).is_some()
            && let Some(text) = self.with(column, direction)
        {
            return text;
        }
        direction.map_or_else(String::new, |direction| self.term(column, direction))
    }

    /// The text with `column` in `direction`, or without it, and the rest as it was typed.
    /// A new column goes last. `None` when the text cannot be read to its end.
    pub fn with(&self, column: &str, direction: Option<Direction>) -> Option<String> {
        let terms = self.terms.as_ref()?;
        let mut text = self.text.clone();
        match (self.find(column), direction) {
            (Some((at, _)), None) => {
                let span = &terms[at].span;
                let gone = match (at.checked_sub(1), terms.get(at + 1)) {
                    (_, Some(next)) => span.start..next.span.start,
                    (Some(previous), None) => terms[previous].span.end..span.end,
                    (None, None) => span.clone(),
                };
                text.replace_range(gone, "");
            }
            (Some((_, found)), Some(direction)) => match (&found.keyword, direction) {
                (Some(keyword), _) => text.replace_range(keyword.clone(), keyword_of(direction)),
                (None, Direction::Descending) => text.insert_str(found.end, " desc"),
                (None, Direction::Ascending) => {}
            },
            (None, None) => {}
            (None, Some(direction)) => {
                let term = self.term(column, direction);
                match terms.last() {
                    Some(last) => text.insert_str(last.span.end, &format!(", {term}")),
                    None => text = term,
                }
            }
        }
        Some(text)
    }

    fn terms(&self) -> &[Term] {
        self.terms.as_deref().unwrap_or_default()
    }

    fn find(&self, column: &str) -> Option<(usize, &ColumnTerm)> {
        // Only PostgreSQL tells names apart by their case.
        let same = |name: &str| match self.engine {
            Engine::Postgres => name == column,
            _ => name.eq_ignore_ascii_case(column),
        };
        let columns = self.terms().iter().enumerate();
        columns
            .filter_map(|(at, term)| Some((at, term.column.as_ref()?)))
            .find(|(_, term)| same(&term.name))
    }

    fn term(&self, column: &str, direction: Direction) -> String {
        let name = quote_for(self.engine)(column);
        match direction {
            Direction::Ascending => name.into_owned(),
            Direction::Descending => format!("{name} desc"),
        }
    }
}

fn keyword_of(direction: Direction) -> &'static str {
    match direction {
        Direction::Ascending => "asc",
        Direction::Descending => "desc",
    }
}

/// The terms of an ORDER BY; `None` when one is empty, as after a last comma.
fn terms(engine: Engine, code: &Code<'_>) -> Option<Vec<Term>> {
    let end = code.len() - 1;
    let mut terms = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < end {
        if code.kind(at) == Some(TokenKind::OpenParen) {
            at = code.closing(at);
        } else if code.is_symbol(at, ",") {
            terms.push(term(engine, code, start..at)?);
            start = at + 1;
        }
        at += 1;
    }
    if end > 0 {
        terms.push(term(engine, code, start..end)?);
    }
    Some(terms)
}

fn term(engine: Engine, code: &Code<'_>, tokens: Range<usize>) -> Option<Term> {
    let last = tokens
        .end
        .checked_sub(1)
        .filter(|&last| last >= tokens.start)?;
    Some(Term {
        span: code.span(tokens.start).start..code.span(last).end,
        column: column(engine, code, tokens),
    })
}

/// The column of a term made of its name, a direction and where the nulls go.
fn column(engine: Engine, code: &Code<'_>, tokens: Range<usize>) -> Option<ColumnTerm> {
    let mut name = tokens.start;
    code.identifier(name)?;
    // The grid reads one table, so what qualifies the name says nothing more.
    while code.is_symbol(name + 1, ".") {
        name += 2;
    }
    let read = match engine {
        Engine::Postgres => code.name(name)?,
        _ => code.identifier(name)?,
    };
    let mut at = name + 1;
    let descending = code.is(at, "desc");
    let keyword = (descending || code.is(at, "asc")).then(|| code.span(at));
    at += usize::from(keyword.is_some());
    if code.is(at, "nulls") && code.is_any(at + 1, &["first", "last"]) {
        at += 2;
    }
    (at == tokens.end).then(|| ColumnTerm {
        name: read,
        end: code.span(name).end,
        keyword,
        direction: match descending {
            true => Direction::Descending,
            false => Direction::Ascending,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::{Ascending, Descending};

    fn order(engine: Engine, text: &str) -> Order {
        Order::read(engine, text).expect("an engine with SQL")
    }

    /// The text after a click on each of `clicks`, with whether it adds.
    fn clicked(engine: Engine, text: &str, clicks: &[(&str, bool)]) -> Vec<String> {
        let mut text = text.to_owned();
        let click = |&(column, add): &(&str, bool)| {
            let order = order(engine, &text);
            let next = order.next(column, add);
            text = match add {
                true => order.with(column, next).expect("readable"),
                false => order.only(column, next),
            };
            text.clone()
        };
        clicks.iter().map(click).collect()
    }

    #[test]
    fn a_click_goes_through_ascending_descending_and_none() {
        let clicks = [("id", false); 4];
        assert_eq!(
            clicked(Engine::Postgres, "", &clicks),
            ["id", "id desc", "", "id"]
        );
        // Another column takes its place, and one of several is then alone.
        assert_eq!(
            clicked(Engine::Postgres, "id desc", &[("total", false)]),
            ["total"]
        );
        assert_eq!(
            clicked(Engine::Postgres, "id, total desc", &[("total", false)]),
            ["total"]
        );
    }

    #[test]
    fn an_added_column_goes_last_and_changes_where_it_is() {
        let clicks = [("b", true), ("a", true), ("b", true), ("a", true)];
        assert_eq!(
            clicked(Engine::Postgres, "a", &clicks),
            ["a, b", "a desc, b", "a desc, b desc", "b desc"]
        );
        let last = clicked(Engine::Postgres, "a, b desc", &[("b", true)]);
        assert_eq!(last, ["a"]);
    }

    #[test]
    fn names_are_quoted_as_the_engine_does_and_read_back() {
        let name = "Order ]`\"Id";
        for (engine, quoted) in [
            (Engine::Postgres, "\"Order ]`\"\"Id\""),
            (Engine::Sqlite, "\"Order ]`\"\"Id\""),
            (Engine::MySql, "`Order ]``\"Id`"),
            (Engine::SqlServer, "[Order ]]`\"Id]"),
        ] {
            let descending = format!("{quoted} desc");
            assert_eq!(
                clicked(engine, "", &[(name, false); 3]),
                [quoted, &descending, ""]
            );
        }
    }

    #[test]
    fn typed_text_stays_around_the_change() {
        let typed = "lower(name, 'a,b') DESC,  Id  ASC nulls last /* why */";
        let order = order(Engine::Postgres, typed);
        assert_eq!(order.len(), 2);
        assert_eq!(order.of("id"), Some((2, Ascending)));
        assert_eq!(
            order.with("id", Some(Descending)).as_deref(),
            Some("lower(name, 'a,b') DESC,  Id  desc nulls last /* why */")
        );
        assert_eq!(
            order.with("id", None).as_deref(),
            Some("lower(name, 'a,b') DESC /* why */")
        );
        assert_eq!(
            order.with("total", Some(Descending)).as_deref(),
            Some("lower(name, 'a,b') DESC,  Id  ASC nulls last, total desc /* why */")
        );
    }

    #[test]
    fn only_columns_are_read_back() {
        let postgres = |text| order(Engine::Postgres, text);
        assert_eq!(postgres("s.t.id desc").of("id"), Some((1, Descending)));
        assert_eq!(postgres("\"Id\"").of("id"), None);
        assert_eq!(postgres("ID").of("id"), Some((1, Ascending)));
        let insensitive = order(Engine::MySql, "`ID`");
        assert_eq!(insensitive.of("id"), Some((1, Ascending)));
        for text in ["id + 1", "id::text", "-id", "2", "'id'", "id collate \"C\""] {
            let order = postgres(text);
            assert_eq!((order.len(), order.of("id")), (1, None), "{text}");
        }
    }

    #[test]
    fn nothing_is_added_to_a_text_left_open() {
        for text in [
            "id,",
            "\"id",
            "lower(id",
            "id)",
            "id; drop table t",
            "id /*",
        ] {
            let order = order(Engine::Postgres, text);
            assert_eq!(order.of("id"), None, "{text}");
            assert_eq!(order.with("total", Some(Ascending)), None, "{text}");
            assert_eq!(order.only("total", Some(Ascending)), "total", "{text}");
        }
        assert_eq!(Order::read(Engine::MongoDb, ""), None);
    }
}
