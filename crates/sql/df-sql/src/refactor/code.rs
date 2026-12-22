//! The significant tokens of one statement, with their parentheses paired, and the
//! text edits a refactoring applies to it.

use std::ops::Range;

use super::RefactorError;
use crate::lexer::{Token, TokenKind, tokenize};

pub(super) struct Code<'a> {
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
        let mut tokens = tokenize(sql);
        tokens.retain(|t| !t.kind.is_trivia());
        let mut closing = vec![0; tokens.len()];
        let mut open = Vec::new();
        let unbalanced = RefactorError::Unsupported("unbalanced parentheses");
        for (i, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::OpenParen => open.push(i),
                TokenKind::CloseParen => closing[open.pop().ok_or(unbalanced.clone())?] = i,
                _ => {}
            }
        }
        if !open.is_empty() {
            return Err(unbalanced);
        }
        Ok(Self {
            sql,
            tokens,
            closing,
        })
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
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
        match self.kind(i)? {
            TokenKind::Word => Some(self.text(i).to_ascii_lowercase()),
            TokenKind::QuotedIdent => {
                let text = self.text(i);
                Some(text.get(1..text.len() - 1)?.replace("\"\"", "\""))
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
