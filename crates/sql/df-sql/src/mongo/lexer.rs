use std::ops::Range;

use super::SyntaxError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Word(String),
    /// As written, without a sign.
    Number(String),
    /// Unescaped.
    Text(String),
    Regex {
        pattern: String,
        options: String,
    },
    Symbol(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
}

/// Reads one token at a time; blanks and comments are skipped.
pub(super) struct Lexer<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    pub fn next(&mut self) -> Result<Option<Token>, SyntaxError> {
        self.skip_blanks()?;
        let start = self.at;
        let Some(first) = self.peek() else {
            return Ok(None);
        };
        let kind = match first {
            '"' | '\'' => self.string(first)?,
            '/' => self.regex()?,
            '0'..='9' => self.number(),
            '.' if self.rest()[1..].starts_with(|c: char| c.is_ascii_digit()) => self.number(),
            c if is_word_start(c) => Kind::Word(self.take_while(is_word)),
            '{' | '}' | '[' | ']' | '(' | ')' | ',' | ':' | '.' | ';' | '-' | '+' => {
                self.bump();
                Kind::Symbol(first)
            }
            other => {
                return Err(SyntaxError::new(format!("unexpected `{other}`"), start));
            }
        };
        Ok(Some(Token {
            kind,
            span: start..self.at,
        }))
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.at += next.len_utf8();
        Some(next)
    }

    fn take_while(&mut self, belongs: impl Fn(char) -> bool) -> String {
        let rest = self.rest();
        let end = rest.find(|c| !belongs(c)).unwrap_or(rest.len());
        self.at += end;
        rest[..end].to_owned()
    }

    fn skip_blanks(&mut self) -> Result<(), SyntaxError> {
        loop {
            self.take_while(char::is_whitespace);
            let rest = self.rest();
            if rest.starts_with("//") {
                self.at += rest.find('\n').unwrap_or(rest.len());
            } else if rest.starts_with("/*") {
                let end = rest
                    .find("*/")
                    .ok_or_else(|| SyntaxError::new("the comment is not closed", self.at))?;
                self.at += end + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn number(&mut self) -> Kind {
        let mut text = String::new();
        while let Some(next) = self.peek() {
            let signs_exponent = matches!(next, '+' | '-') && text.ends_with(['e', 'E']);
            if !(next == '.' || next.is_ascii_alphanumeric() || signs_exponent) {
                break;
            }
            text.push(next);
            self.bump();
        }
        Kind::Number(text)
    }

    fn string(&mut self, quote: char) -> Result<Kind, SyntaxError> {
        let start = self.at;
        let unclosed = || SyntaxError::new("the string is not closed", start);
        self.bump();
        let mut text = String::new();
        loop {
            match self.bump().ok_or_else(unclosed)? {
                '\n' => return Err(unclosed()),
                '\\' => {
                    let escaped = self.bump().ok_or_else(unclosed)?;
                    text.extend(self.escape(escaped)?);
                }
                c if c == quote => return Ok(Kind::Text(text)),
                c => text.push(c),
            }
        }
    }

    /// What the escape `\{escaped}` stands for; nothing for a line continued.
    fn escape(&mut self, escaped: char) -> Result<Option<char>, SyntaxError> {
        Ok(Some(match escaped {
            '\n' => return Ok(None),
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' => '\0',
            'x' => return self.code_point(2).map(Some),
            'u' => return self.code_point(4).map(Some),
            other => other,
        }))
    }

    /// The character of the next `digits` hex digits, or of a surrogate pair they start.
    fn code_point(&mut self, digits: usize) -> Result<char, SyntaxError> {
        let start = self.at;
        let invalid = || SyntaxError::new("the escape is not a character", start);
        let first = self.hex(digits).ok_or_else(invalid)?;
        let code = if (0xD800..0xDC00).contains(&first) && self.rest().starts_with("\\u") {
            self.at += 2;
            let second = self.hex(4).ok_or_else(invalid)?;
            let low = second
                .checked_sub(0xDC00)
                .filter(|low| *low < 0x400)
                .ok_or_else(invalid)?;
            0x10000 + ((first - 0xD800) << 10) + low
        } else {
            first
        };
        char::from_u32(code).ok_or_else(invalid)
    }

    fn hex(&mut self, digits: usize) -> Option<u32> {
        let text = self.rest().get(..digits)?;
        // `from_str_radix` alone would accept a sign.
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.at += digits;
        u32::from_str_radix(text, 16).ok()
    }

    fn regex(&mut self) -> Result<Kind, SyntaxError> {
        let start = self.at;
        self.bump();
        let mut pattern = String::new();
        let mut in_class = false;
        loop {
            match self.bump() {
                None | Some('\n') => {
                    return Err(SyntaxError::new(
                        "the regular expression is not closed",
                        start,
                    ));
                }
                Some('/') if !in_class => break,
                Some('\\') => match self.bump() {
                    // Only the literal needs `/` escaped.
                    Some('/') => pattern.push('/'),
                    escaped => {
                        pattern.push('\\');
                        pattern.extend(escaped);
                    }
                },
                Some(c) => {
                    in_class = c == '[' || in_class && c != ']';
                    pattern.push(c);
                }
            }
        }
        let options = self.take_while(|c| c.is_ascii_alphabetic());
        Ok(Kind::Regex { pattern, options })
    }
}

pub(super) fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

pub(super) fn is_word(c: char) -> bool {
    is_word_start(c) || c.is_numeric()
}
