//! An error-tolerant lexer: it never fails, so it works on half-typed text. It follows
//! PostgreSQL unless it is given another dialect, and knows only what statement splitting
//! and classification need; highlighting and completion come later (P-05).

mod scan;

use std::ops::Range;

pub use scan::is_word_continue;

use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Whitespace,
    Comment,
    /// Bare word: keyword or unquoted identifier.
    Word,
    QuotedIdent,
    /// Any string literal, including `E'..'` and `$tag$..$tag$`.
    String,
    Number,
    /// Positional parameter such as `$1`.
    Parameter,
    Semicolon,
    OpenParen,
    CloseParen,
    /// Any other punctuation or operator character.
    Symbol,
}

impl TokenKind {
    /// Whitespace and comments do not change what a statement means.
    pub fn is_trivia(self) -> bool {
        matches!(self, Self::Whitespace | Self::Comment)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Byte range in the source.
    pub span: Range<usize>,
}

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.span.clone()]
    }
}

/// Splits `source` into tokens that cover it completely and in order, as PostgreSQL does.
pub fn tokenize(source: &str) -> Vec<Token> {
    tokenize_as(Dialect::Postgres, source)
}

/// [`tokenize`] with the comments and quotes of `dialect`.
pub fn tokenize_as(dialect: Dialect, source: &str) -> Vec<Token> {
    let mut scanner = scan::Scanner::new(dialect, source);
    let mut tokens = Vec::new();
    while let Some(token) = scanner.next_token() {
        tokens.push(token);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::TokenKind::*;
    use super::*;

    fn kinds(source: &str) -> Vec<(TokenKind, &str)> {
        kinds_as(Dialect::Postgres, source)
    }

    fn kinds_as(dialect: Dialect, source: &str) -> Vec<(TokenKind, &str)> {
        tokenize_as(dialect, source)
            .into_iter()
            .filter(|t| t.kind != Whitespace)
            .map(|t| (t.kind, &source[t.span]))
            .collect()
    }

    #[test]
    fn covers_the_whole_source() {
        let source = "select 'a''b', \"x\"\"y\" -- c\n/* a /* nested */ b */ $q$;$q$ from t;";
        let tokens = tokenize(source);
        let rebuilt: std::string::String = tokens.iter().map(|t| t.text(source)).collect();
        assert_eq!(rebuilt, source);
    }

    #[test]
    fn recognises_quotes_comments_and_dollar_strings() {
        assert_eq!(
            kinds("select 'a;b', E'x\\'y', \"q;\", $f$ ; $f$, $1 -- ;\n/* /* ; */ */;"),
            vec![
                (Word, "select"),
                (String, "'a;b'"),
                (Symbol, ","),
                (String, "E'x\\'y'"),
                (Symbol, ","),
                (QuotedIdent, "\"q;\""),
                (Symbol, ","),
                (String, "$f$ ; $f$"),
                (Symbol, ","),
                (Parameter, "$1"),
                (Comment, "-- ;\n"),
                (Comment, "/* /* ; */ */"),
                (Semicolon, ";"),
            ]
        );
    }

    #[test]
    fn dollar_inside_identifier_is_not_a_quote() {
        assert_eq!(kinds("a$b"), vec![(Word, "a$b")]);
    }

    #[test]
    fn unterminated_constructs_run_to_the_end() {
        assert_eq!(kinds("'abc"), vec![(String, "'abc")]);
        assert_eq!(kinds("/* abc"), vec![(Comment, "/* abc")]);
        assert_eq!(kinds("$$ abc"), vec![(String, "$$ abc")]);
    }

    #[test]
    fn each_dialect_has_its_own_comments_and_quotes() {
        assert_eq!(
            kinds_as(
                Dialect::MySql,
                "`a``b` 'it\\'s' # it's\n--1 -- c\n/* /* */ x"
            ),
            vec![
                (QuotedIdent, "`a``b`"),
                (String, "'it\\'s'"),
                (Comment, "# it's\n"),
                (Symbol, "-"),
                (Symbol, "-"),
                (Number, "1"),
                (Comment, "-- c\n"),
                (Comment, "/* /* */"),
                (Word, "x"),
            ]
        );
        assert_eq!(
            kinds_as(Dialect::SqlServer, "[a]]b] #t 'a\\'"),
            vec![
                (QuotedIdent, "[a]]b]"),
                (Symbol, "#"),
                (Word, "t"),
                (String, "'a\\'"),
            ]
        );
        assert_eq!(
            kinds_as(Dialect::Sqlite, "[a] `b`"),
            vec![(QuotedIdent, "[a]"), (QuotedIdent, "`b`")]
        );
    }
}
