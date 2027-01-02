//! Finds the databases a script has `mysql` switch to.
//!
//! This follows how the client cuts a script into statements with `--binary-mode`: quotes,
//! comments, `/*! */` comments whose text runs, and `delimiter` lines. A `use` is read by the
//! server, at the start of a statement. Nothing is refused here for what it does, only a
//! script this cannot follow.

use std::path::Path;

use crate::CoreError;
use crate::dump::script::{Found, Lines, Script, read_lines};

const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
/// A version no server has: MariaDB's tools write their own command inside one.
const NEVER_RUN: [&[u8]; 2] = [b"/*!999999", b"/*M!999999"];
const NO_BACKSLASH_ESCAPES: &[u8] = b"no_backslash_escapes";

pub(in crate::dump) async fn read_script(path: &Path) -> Result<Script, CoreError> {
    read_lines::<Scanner>(path).await
}

/// What the next byte is part of.
#[derive(Debug, Default)]
enum Inside {
    #[default]
    Sql,
    /// `'…'`, `"…"` or `` `…` ``
    Quote(u8),
    /// `/* … */`
    Comment,
    /// With its delimiter, both `$` included.
    Dollar(Vec<u8>),
}

/// What the server's statement has begun with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Statement {
    #[default]
    Start,
    /// The database comes next.
    Use,
    Set,
    Other,
}

#[derive(Debug)]
struct Scanner {
    inside: Inside,
    statement: Statement,
    /// What the client sends as one: `;` until a `delimiter` line.
    delimiter: Vec<u8>,
    /// The client holds part of a statement, so a `delimiter` is a word of it.
    pending: bool,
    /// The statement sets `sql_mode`, and names the mode that ends backslash escapes.
    sets_mode: bool,
    names_mode: bool,
    /// A backslash in quotes stands for itself.
    literal_backslash: bool,
    found: Found,
}

impl Default for Scanner {
    fn default() -> Self {
        Self {
            inside: Inside::default(),
            statement: Statement::default(),
            delimiter: b";".to_vec(),
            pending: false,
            sets_mode: false,
            names_mode: false,
            literal_backslash: false,
            found: Found::default(),
        }
    }
}

impl Lines for Scanner {
    fn take_line(&mut self, number: u64, text: &[u8]) -> Result<(), CoreError> {
        let text = match number {
            1 => text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text),
            _ => text,
        };
        self.scan(text).map_err(|reason| unreadable(number, reason))
    }

    fn end(self, number: u64) -> Result<Found, CoreError> {
        match self.inside {
            Inside::Sql => Ok(self.found),
            _ => Err(unreadable(
                number,
                "the script ends in a quote or a comment",
            )),
        }
    }
}

fn unreadable(line: u64, reason: &str) -> CoreError {
    CoreError::MalformedFile {
        line,
        reason: reason.to_owned(),
    }
}

impl Scanner {
    /// Fails with why the line cannot be followed.
    fn scan(&mut self, line: &[u8]) -> Result<(), &'static str> {
        // Nothing but blanks and comments so far, where the client takes a `delimiter`.
        let mut first = matches!(self.inside, Inside::Sql);
        let mut at = 0;
        while at < line.len() {
            let rest = &line[at..];
            at += match &self.inside {
                Inside::Sql if rest.starts_with(&self.delimiter) => {
                    self.end_statement();
                    self.pending = false;
                    first = false;
                    self.delimiter.len()
                }
                Inside::Sql => self.token(line, at, &mut first)?,
                Inside::Comment if rest.starts_with(b"*/") => self.leave(2),
                Inside::Comment => 1,
                &Inside::Quote(quote) => match rest {
                    // A backslash never takes a backtick along with it.
                    [b'\\', next, ..]
                        if !self.literal_backslash && !(quote == b'`' && *next == b'`') =>
                    {
                        2
                    }
                    [byte, ..] if *byte == quote => self.leave(1),
                    _ => 1,
                },
                Inside::Dollar(tag) if rest.starts_with(tag) => {
                    let length = tag.len();
                    self.leave(length)
                }
                Inside::Dollar(_) => 1,
            };
        }
        Ok(())
    }

    fn leave(&mut self, length: usize) -> usize {
        self.inside = Inside::Sql;
        length
    }

    /// Reads what is at `at`, outside quotes and comments, and returns its length.
    fn token(&mut self, line: &[u8], at: usize, first: &mut bool) -> Result<usize, &'static str> {
        let rest = &line[at..];
        let byte = rest[0];
        if is_blank(byte) {
            return Ok(1);
        }
        let dashes = rest.starts_with(b"--") && rest.get(2).is_none_or(|&b| is_blank(b));
        if byte == b'#' || dashes {
            return Ok(rest.len());
        }
        if rest.starts_with(b"/*") {
            let versioned = [&b"/*!"[..], b"/*M!"]
                .into_iter()
                .find(|open| rest.starts_with(open));
            let never = NEVER_RUN.iter().any(|open| rest.starts_with(open));
            return Ok(match versioned {
                // What it holds runs, after the version.
                Some(open) if !never => {
                    let version = rest[open.len()..].iter();
                    open.len() + version.take_while(|b| b.is_ascii_digit()).count()
                }
                _ => {
                    self.inside = Inside::Comment;
                    2
                }
            });
        }
        // Closes a versioned comment.
        if rest.starts_with(b"*/") {
            return Ok(2);
        }
        let was_first = std::mem::replace(first, false);
        if byte == b'\\' {
            // `\u` is `use`. The client stops at every other command but its own.
            if rest.get(1) == Some(&b'u') && self.statement == Statement::Start {
                self.pending = true;
                self.statement = Statement::Use;
            }
            return Ok(2.min(rest.len()));
        }
        if byte == b';' {
            // The server ends a statement here, also inside what the client sends as one.
            self.pending = true;
            self.end_statement();
            return Ok(1);
        }
        let pending = std::mem::replace(&mut self.pending, true);
        if self.statement == Statement::Use && matches!(byte, b'`' | b'"') {
            let (name, length) = quoted_name(rest).ok_or("a database name without its end")?;
            self.switch(&name)?;
            return Ok(length);
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            self.symbol();
            self.names_mode |=
                self.statement == Statement::Set && contains(rest, NO_BACKSLASH_ESCAPES);
            self.inside = Inside::Quote(byte);
            return Ok(1);
        }
        let after_word = at > 0 && is_word(line[at - 1]);
        if byte == b'$' && !after_word {
            let tag = rest[1..].iter().take_while(|&&b| is_word(b) && b != b'$');
            let end = 1 + tag.count();
            if rest.get(end) == Some(&b'$') {
                self.symbol();
                self.inside = Inside::Dollar(rest[..=end].to_vec());
                return Ok(end + 1);
            }
        }
        if !is_word(byte) {
            self.symbol();
            return Ok(1);
        }
        let length = (1..rest.len())
            .find(|&end| !is_word(rest[end]) || rest[end..].starts_with(&self.delimiter))
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(length);
        let is = |name: &str| word.eq_ignore_ascii_case(name.as_bytes());
        if !pending && is("delimiter") && after.first().is_none_or(|&b| is_blank(b)) {
            // Elsewhere the client takes it later, with what follows it.
            if !was_first {
                return Err("`delimiter` does not start its line");
            }
            self.pending = false;
            self.set_delimiter(after);
            return Ok(rest.len());
        }
        match self.statement {
            Statement::Use => self.switch(word)?,
            Statement::Start if is("use") => self.statement = Statement::Use,
            // It lasts no longer than the session.
            Statement::Start if is("set") => self.statement = Statement::Set,
            Statement::Set => {
                let assigned = after.trim_ascii_start();
                self.sets_mode |=
                    is("sql_mode") && (assigned.starts_with(b"=") || assigned.starts_with(b":="));
            }
            _ => self.symbol(),
        }
        Ok(length)
    }

    fn switch(&mut self, name: &[u8]) -> Result<(), &'static str> {
        let name = std::str::from_utf8(name).map_err(|_| "a database name that is not UTF-8")?;
        self.found.switch(name);
        self.statement = Statement::Other;
        Ok(())
    }

    /// Anything but what starts a `use` or a `set`.
    fn symbol(&mut self) {
        match self.statement {
            Statement::Start => {
                self.found.begin();
                self.statement = Statement::Other;
            }
            Statement::Use => self.statement = Statement::Other,
            Statement::Set | Statement::Other => {}
        }
    }

    fn end_statement(&mut self) {
        if self.sets_mode {
            self.literal_backslash = self.names_mode;
        }
        self.sets_mode = false;
        self.names_mode = false;
        self.statement = Statement::Start;
    }

    /// Takes what follows `delimiter`, unless the client would refuse it and keep its own.
    fn set_delimiter(&mut self, argument: &[u8]) {
        let argument = argument.trim_ascii_start();
        let delimiter = match argument.first() {
            Some(&quote @ (b'\'' | b'"' | b'`')) => argument[1..].split(|&b| b == quote).next(),
            _ => argument.split(|&b| is_blank(b)).next(),
        };
        if let Some(delimiter) = delimiter.filter(|d| !d.is_empty() && !d.contains(&b'\\')) {
            self.delimiter = delimiter.to_vec();
        }
    }
}

/// The name quoted at the start of `text`, where a doubled quote stands for one, and the
/// length read. `None` when it does not end there.
fn quoted_name(text: &[u8]) -> Option<(Vec<u8>, usize)> {
    let quote = text[0];
    let mut name = Vec::new();
    let mut at = 1;
    loop {
        let byte = *text.get(at)?;
        at += 1;
        if byte == quote {
            if text.get(at) != Some(&quote) {
                return Some((name, at));
            }
            at += 1;
        }
        name.push(byte);
    }
}

fn is_blank(b: u8) -> bool {
    b.is_ascii_whitespace() || b == b'\x0b'
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || !b.is_ascii()
}

fn contains(text: &[u8], wanted: &[u8]) -> bool {
    text.windows(wanted.len())
        .any(|part| part.eq_ignore_ascii_case(wanted))
}

#[cfg(test)]
mod tests;
