use super::{Token, TokenKind};
use crate::Dialect;

pub(super) struct Scanner<'a> {
    dialect: Dialect,
    source: &'a str,
    pos: usize,
}

impl<'a> Scanner<'a> {
    pub(super) fn new(dialect: Dialect, source: &'a str) -> Self {
        Self {
            dialect,
            source,
            pos: 0,
        }
    }

    pub(super) fn next_token(&mut self) -> Option<Token> {
        let start = self.pos;
        let c = self.peek(0)?;
        let kind = match c {
            c if c.is_whitespace() => self.whitespace(),
            '-' if self.peek(1) == Some('-') && self.dashes_comment() => self.line_comment(),
            '#' if self.dialect == Dialect::MySql => self.line_comment(),
            '/' if self.peek(1) == Some('*') => self.block_comment(),
            '\'' => self.quoted('\'', self.dialect == Dialect::MySql),
            'e' | 'E' if self.dialect == Dialect::Postgres && self.peek(1) == Some('\'') => {
                self.bump();
                self.quoted('\'', true)
            }
            '"' => self.quoted_ident('"'),
            '`' if matches!(self.dialect, Dialect::MySql | Dialect::Sqlite) => {
                self.quoted_ident('`')
            }
            '[' if matches!(self.dialect, Dialect::SqlServer | Dialect::Sqlite) => {
                self.quoted_ident(']')
            }
            '$' if self.dialect == Dialect::Postgres => self.dollar(),
            ';' => self.single(TokenKind::Semicolon),
            '(' => self.single(TokenKind::OpenParen),
            ')' => self.single(TokenKind::CloseParen),
            c if c.is_ascii_digit() => self.number(),
            c if is_word_start(c) => self.word(),
            _ => self.single(TokenKind::Symbol),
        };
        Some(Token {
            kind,
            span: start..self.pos,
        })
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.source[self.pos..].chars().nth(ahead)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn bump_while(&mut self, keep: impl Fn(char) -> bool) {
        while self.peek(0).is_some_and(&keep) {
            self.bump();
        }
    }

    fn single(&mut self, kind: TokenKind) -> TokenKind {
        self.bump();
        kind
    }

    fn whitespace(&mut self) -> TokenKind {
        self.bump_while(char::is_whitespace);
        TokenKind::Whitespace
    }

    fn word(&mut self) -> TokenKind {
        self.bump_while(is_word_continue);
        TokenKind::Word
    }

    fn number(&mut self) -> TokenKind {
        self.bump_while(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        TokenKind::Number
    }

    fn line_comment(&mut self) -> TokenKind {
        self.bump_while(|c| c != '\n');
        self.bump();
        TokenKind::Comment
    }

    /// MySQL reads `--` as two minus signs unless a blank follows.
    fn dashes_comment(&self) -> bool {
        self.dialect != Dialect::MySql || self.peek(2).is_none_or(char::is_whitespace)
    }

    /// Block comments nest in PostgreSQL and SQL Server.
    fn block_comment(&mut self) -> TokenKind {
        self.pos += 2;
        let nests = matches!(self.dialect, Dialect::Postgres | Dialect::SqlServer);
        let mut depth = 1;
        while depth > 0 {
            match (self.peek(0), self.peek(1)) {
                (None, _) => break,
                (Some('/'), Some('*')) if nests => {
                    self.pos += 2;
                    depth += 1;
                }
                (Some('*'), Some('/')) => {
                    self.pos += 2;
                    depth -= 1;
                }
                _ => {
                    self.bump();
                }
            }
        }
        TokenKind::Comment
    }

    /// An identifier that ends at `close`.
    fn quoted_ident(&mut self, close: char) -> TokenKind {
        self.quoted(close, self.dialect == Dialect::MySql && close == '"');
        TokenKind::QuotedIdent
    }

    /// A quoted string or identifier that ends at `quote`; a doubled one stands for
    /// itself, and in PostgreSQL's `E'..'` strings and all of MySQL's a backslash escapes
    /// the next character.
    fn quoted(&mut self, quote: char, backslash_escapes: bool) -> TokenKind {
        self.bump();
        while let Some(c) = self.bump() {
            if backslash_escapes && c == '\\' {
                self.bump();
            } else if c == quote {
                if self.peek(0) == Some(quote) {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        TokenKind::String
    }

    /// `$1` is a parameter, `$tag$...$tag$` a string, anything else a symbol.
    fn dollar(&mut self) -> TokenKind {
        let rest = &self.source[self.pos + 1..];
        if rest.starts_with(|c: char| c.is_ascii_digit()) {
            self.bump();
            self.bump_while(|c| c.is_ascii_digit());
            return TokenKind::Parameter;
        }
        let tag_len = rest
            .find(|c: char| !is_word_continue(c) || c == '$')
            .unwrap_or(rest.len());
        let tag_is_valid = rest[..tag_len].chars().next().is_none_or(is_word_start);
        if !tag_is_valid || !rest[tag_len..].starts_with('$') {
            return self.single(TokenKind::Symbol);
        }
        let delimiter = &self.source[self.pos..self.pos + tag_len + 2];
        let body_start = self.pos + delimiter.len();
        self.pos = match self.source[body_start..].find(delimiter) {
            Some(end) => body_start + end + delimiter.len(),
            None => self.source.len(),
        };
        TokenKind::String
    }
}

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

/// Whether `c` can continue a bare word, so that two such characters are one word.
pub fn is_word_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}
