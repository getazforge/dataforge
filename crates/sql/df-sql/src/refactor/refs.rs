//! Where a statement names relations: the items of its `from` lists and joins, the
//! targets of data changes, column qualifiers and nested `with` clauses.

use super::RefactorError;
use super::code::Code;
use super::with;
use crate::lexer::TokenKind;

/// Words that may follow a `from` item and therefore are not its alias.
const AFTER_ITEM: &[&str] = &[
    "cross",
    "except",
    "fetch",
    "for",
    "full",
    "group",
    "having",
    "inner",
    "intersect",
    "join",
    "left",
    "limit",
    "natural",
    "offset",
    "on",
    "order",
    "returning",
    "right",
    "set",
    "tablesample",
    "union",
    "using",
    "when",
    "where",
    "window",
];

/// Words that end a `from` list.
const ENDS_FROM: &[&str] = &[
    "except",
    "fetch",
    "for",
    "group",
    "having",
    "intersect",
    "limit",
    "offset",
    "order",
    "returning",
    "select",
    "set",
    "union",
    "where",
    "window",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    /// A name without a schema: a table or a common table expression.
    Table,
    /// `schema.table`.
    Qualified,
    /// The table a statement inserts into, updates or deletes from.
    Target,
    Function,
    Subquery,
    /// A parenthesised join.
    Join,
}

pub(super) struct Item {
    pub kind: ItemKind,
    /// The name token, or the `(` of a subquery or join.
    pub at: usize,
    /// The last token before the alias.
    pub end: usize,
    pub alias: Option<usize>,
    pub lateral: bool,
}

impl Item {
    /// The table or function name, for the items that have one.
    pub fn table(&self, code: &Code<'_>) -> Option<String> {
        match self.kind {
            ItemKind::Subquery | ItemKind::Join => None,
            _ => code.name(self.at),
        }
    }

    /// The name the rest of the query uses for this item.
    pub fn exposed(&self, code: &Code<'_>) -> Option<String> {
        match self.alias {
            Some(alias) => code.name(alias),
            None => self.table(code),
        }
    }
}

#[derive(Default)]
pub(super) struct Refs {
    pub items: Vec<Item>,
    /// Tokens used as `name.column`.
    pub qualifiers: Vec<usize>,
    /// Common table expressions of subqueries: their name and the `(` around them.
    pub nested: Vec<(String, usize)>,
}

impl Refs {
    /// Fails when, among the tokens `in_scope` accepts, `name` also means something
    /// other than the common table expression.
    pub fn check_unshadowed(
        &self,
        code: &Code<'_>,
        name: &str,
        in_scope: impl Fn(usize) -> bool,
    ) -> Result<(), RefactorError> {
        let shadowed = self.nested.iter().any(|(nested, _)| nested == name)
            || self
                .items
                .iter()
                .filter(|item| in_scope(item.at))
                .any(|item| {
                    let is_reference =
                        item.kind == ItemKind::Table && item.table(code).as_deref() == Some(name);
                    !is_reference && item.exposed(code).as_deref() == Some(name)
                });
        if shadowed {
            return Err(RefactorError::Ambiguous(name.to_owned()));
        }
        Ok(())
    }

    /// The `from` items that read the common table expression `name`.
    pub fn references<'a>(
        &'a self,
        code: &'a Code<'_>,
        name: &'a str,
        in_scope: impl Fn(usize) -> bool + 'a,
    ) -> impl Iterator<Item = &'a Item> {
        self.items.iter().filter(move |item| {
            item.kind == ItemKind::Table
                && in_scope(item.at)
                && item.table(code).as_deref() == Some(name)
        })
    }
}

/// What a pair of parentheses, or the statement itself, is in the middle of.
#[derive(Default)]
struct Group {
    /// Only inside a query does `from` start a list: not in `extract(year from x)`.
    query: bool,
    in_from: bool,
    /// The next name is a relation.
    expects_item: bool,
    lateral: bool,
    /// The `from` item these parentheses belong to, recorded when they close.
    item: Option<(ItemKind, usize, bool)>,
}

pub(super) fn scan(code: &Code<'_>) -> Result<Refs, RefactorError> {
    let mut refs = Refs::default();
    let mut groups = vec![Group {
        query: true,
        ..Group::default()
    }];
    let mut function = None;
    let mut i = 0;
    while i < code.len() {
        // `Code::parse` paired the parentheses, so the statement's group is never popped.
        let Some(group) = groups.last_mut() else {
            break;
        };
        match code.kind(i) {
            Some(TokenKind::OpenParen) => {
                let query = code.is_any(i + 1, &["select", "with", "values", "table"]);
                let item = if group.expects_item {
                    group.expects_item = false;
                    let kind = if query {
                        ItemKind::Subquery
                    } else {
                        ItemKind::Join
                    };
                    Some((kind, i, std::mem::take(&mut group.lateral)))
                } else {
                    function.take()
                };
                let join = matches!(item, Some((ItemKind::Join, ..)));
                if let Some(nested) = with::parse(code, i + 1)? {
                    refs.nested
                        .extend(nested.ctes.into_iter().map(|cte| (cte.name, i)));
                }
                groups.push(Group {
                    query: query || join,
                    in_from: join,
                    expects_item: join,
                    lateral: false,
                    item,
                });
            }
            Some(TokenKind::CloseParen) => {
                if let Some((kind, at, lateral)) = groups.pop().and_then(|g| g.item) {
                    refs.items.push(item(code, kind, at, i, lateral));
                }
            }
            Some(TokenKind::Symbol) if code.is_symbol(i, ",") => {
                group.expects_item = group.in_from;
            }
            Some(TokenKind::Word) if starts_item(code, group, i) => {}
            Some(TokenKind::Word) if code.is_any(i, &["into", "update"]) => {
                let at = i + 1 + usize::from(code.is(i + 1, "only"));
                if code.name(at).is_some() {
                    let end = dotted_end(code, at);
                    refs.items
                        .push(item(code, ItemKind::Target, end, end, false));
                    i = end;
                }
            }
            Some(TokenKind::Word) if code.is_any(i, ENDS_FROM) => {
                group.in_from = false;
                group.expects_item = false;
            }
            Some(TokenKind::Word | TokenKind::QuotedIdent) if group.expects_item => {
                group.expects_item = false;
                let lateral = std::mem::take(&mut group.lateral);
                let end = dotted_end(code, i);
                if code.kind(end + 1) == Some(TokenKind::OpenParen) {
                    function = Some((ItemKind::Function, end, lateral));
                } else {
                    let kind = if i > 0
                        && code.is(i - 1, "from")
                        && code.is(i.wrapping_sub(2), "delete")
                    {
                        ItemKind::Target
                    } else if end > i {
                        ItemKind::Qualified
                    } else {
                        ItemKind::Table
                    };
                    refs.items.push(item(code, kind, end, end, lateral));
                }
                i = end;
            }
            Some(TokenKind::Word | TokenKind::QuotedIdent) if is_qualifier(code, i) => {
                refs.qualifiers.push(i);
            }
            _ => {}
        }
        i += 1;
    }
    Ok(refs)
}

/// Handles the words after which a relation is named.
fn starts_item(code: &Code<'_>, group: &mut Group, i: usize) -> bool {
    let from = code.is(i, "from") && group.query && !(i > 0 && code.is(i - 1, "distinct"));
    let using = code.is(i, "using") && code.kind(i + 1) != Some(TokenKind::OpenParen);
    if from || using || code.is(i, "join") {
        group.in_from = true;
        group.expects_item = true;
    } else if code.is(i, "table") {
        group.expects_item = true;
    } else if group.expects_item && code.is(i, "lateral") {
        group.lateral = true;
    } else {
        return group.expects_item && code.is(i, "only");
    }
    true
}

fn item(code: &Code<'_>, kind: ItemKind, at: usize, end: usize, lateral: bool) -> Item {
    let next = end + 1;
    let alias = if code.is(next, "as") {
        Some(next + 1)
    } else {
        let is_alias = code.name(next).is_some() && !code.is_any(next, AFTER_ITEM);
        is_alias.then_some(next)
    };
    Item {
        kind,
        at,
        end,
        alias,
        lateral,
    }
}

/// The last part of the dotted name that starts at `i`.
pub(super) fn dotted_end(code: &Code<'_>, mut i: usize) -> usize {
    while code.is_symbol(i + 1, ".") && code.name(i + 2).is_some() {
        i += 2;
    }
    i
}

/// `name.column` or `name.*`, but not the schema of `schema.table.column`, of a
/// function or of a cast's type.
fn is_qualifier(code: &Code<'_>, i: usize) -> bool {
    let after_dot = i > 0 && code.is_symbol(i - 1, ".");
    let cast_type = i > 1 && code.is_symbol(i - 1, ":") && code.is_symbol(i - 2, ":");
    let schema = code.name(i + 2).is_some()
        && (code.is_symbol(i + 3, ".") || code.kind(i + 3) == Some(TokenKind::OpenParen));
    code.is_symbol(i + 1, ".") && !after_dot && !cast_type && !schema
}
