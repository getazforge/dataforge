//! The significant tokens of one statement, with their parentheses paired, and the
//! text edits a refactoring applies to it.

use std::ops::Range;

use super::RefactorError;
use crate::Dialect;
use crate::lexer::{Token, TokenKind, tokenize_as};

#[derive(Debug)]
pub struct Code<'a> {
    pub sql: &'a str,
    tokens: Vec<Token>,
    /// For each `(`, the index of its `)`; unused for other tokens.
    closing: Vec<usize>,
}

impl<'a> Code<'a> {
    pub fn parse(sql: &'a str) -> Result<Self, RefactorError> {
        if crate::split(sql).len() != 1 {
            return Err(RefactorError::NotOneStatement);
        }
        match Self::read(sql) {
            (code, true) => Ok(code),
            _ => Err(RefactorError::Unsupported("unbalanced parentheses")),
        }
    }

    /// The tokens of a text that may be half-typed, and whether its parentheses all pair.
    /// A `(` left open closes after the last token.
    pub fn read(sql: &'a str) -> (Self, bool) {
        Self::read_as(Dialect::Postgres, sql)
    }

    /// [`Self::read`] with the comments and quotes of `dialect`.
    pub fn read_as(dialect: Dialect, sql: &'a str) -> (Self, bool) {
        let mut tokens = tokenize_as(dialect, sql);
        tokens.retain(|t| !t.kind.is_trivia());
        let mut closing = vec![tokens.len(); tokens.len()];
        let mut open = Vec::new();
        let mut balanced = true;
        for (i, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::OpenParen => open.push(i),
                TokenKind::CloseParen => match open.pop() {
                    Some(at) => closing[at] = i,
                    None => balanced = false,
                },
                _ => {}
            }
        }
        balanced &= open.is_empty();
        let code = Self {
            sql,
            tokens,
            closing,
        };
        (code, balanced)
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn kind(&self, i: usize) -> Option<TokenKind> {
        self.tokens.get(i).map(|t| t.kind)
    }

    /// The index of the `)` that closes the `(` at `open`.
    pub fn closing(&self, open: usize) -> usize {
        self.closing[open]
    }

    pub fn span(&self, i: usize) -> Range<usize> {
        self.tokens[i].span.clone()
    }

    pub fn text(&self, i: usize) -> &'a str {
        self.tokens.get(i).map_or("", |t| t.text(self.sql))
    }

    /// The source from the first byte of token `from` to the last of token `to`.
    pub fn slice(&self, from: usize, to: usize) -> &'a str {
        &self.sql[self.tokens[from].span.start..self.tokens[to].span.end]
    }

    /// Whether token `i` is the bare word `word`, given in lower case.
    pub fn is(&self, i: usize, word: &str) -> bool {
        self.kind(i) == Some(TokenKind::Word) && self.text(i).eq_ignore_ascii_case(word)
    }

    pub fn is_any(&self, i: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(i, word))
    }

    pub fn is_symbol(&self, i: usize, symbol: &str) -> bool {
        self.kind(i) == Some(TokenKind::Symbol) && self.text(i) == symbol
    }

    /// The name token `i` stands for, as the server would read it: unquoted words are
    /// folded to lower case.
    pub fn name(&self, i: usize) -> Option<String> {
        let name = self.identifier(i)?;
        let folds = self.kind(i) == Some(TokenKind::Word);
        Some(if folds {
            name.to_ascii_lowercase()
        } else {
            name
        })
    }

    /// The identifier token `i` as it is written, without its quotes.
    pub fn identifier(&self, i: usize) -> Option<String> {
        let text = self.text(i);
        match self.kind(i)? {
            TokenKind::Word => Some(text.to_owned()),
            TokenKind::QuotedIdent => {
                let quote = text.chars().next_back()?;
                let doubled = format!("{quote}{quote}");
                // One left open has no closing quote to take off.
                let inner = text.get(1..text.len() - 1)?;
                Some(inner.replace(&doubled, &quote.to_string()))
            }
            _ => None,
        }
    }

    /// Applies edits that do not overlap; an empty range inserts.
    pub fn apply(&self, mut edits: Vec<(Range<usize>, String)>) -> String {
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let mut text = self.sql.to_owned();
        for (range, replacement) in edits.into_iter().rev() {
            text.replace_range(range, &replacement);
        }
        text
    }
}
