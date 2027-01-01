//! Refuses a script that would make `psql` run a program, or read or write a file (SEC-27),
//! and finds the databases it connects to.
//!
//! `psql` obeys a backslash command wherever its own lexer sees one outside quotes, comments
//! and `copy` data. This follows that lexer line by line, and takes only the commands
//! `pg_dump` writes.
//!
//! What a script runs can change how `psql` reads the rest of it: with
//! `standard_conforming_strings` off, or in an encoding where a character ends in an ASCII
//! byte, a string ends elsewhere and what looks quoted is a command. No reading of the text
//! can rule that out. So from the first line where it could matter, [`Scanner::doubt`], a
//! dangerous command is refused inside quotes and data too.

mod stamp;

use std::path::Path;

use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::CoreError;
use stamp::Stamp;

const BUFFER: usize = 1 << 20;
/// `pg_dump`'s header runs this; like a `set`, it stores nothing.
const SEARCH_PATH: &[u8] = b"SELECT pg_catalog.set_config('search_path', '', false);";
/// Of a refused command, as it is told.
const SHOWN: usize = 40;

/// The commands that run a program, touch a file, connect elsewhere, or set a variable
/// `psql` would then read as part of the script.
const DANGEROUS: [&str; 31] = [
    "!",
    "c",
    "cd",
    "connect",
    "copy",
    "e",
    "edit",
    "ef",
    "ev",
    "g",
    "getenv",
    "gexec",
    "gset",
    "gx",
    "i",
    "include",
    "include_relative",
    "ir",
    "lo_export",
    "lo_import",
    "o",
    "out",
    "password",
    "prompt",
    "s",
    "set",
    "setenv",
    "unrestrict",
    "w",
    "watch",
    "write",
];

/// A script that was read to its end and is safe to hand to `psql`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    databases: Vec<String>,
    /// Some statement runs before the first `\connect`.
    runs_first: bool,
    /// Of the file as it was read; `None` when it was missing.
    stamp: Option<Stamp>,
}

impl Script {
    /// The databases it runs in when `psql` is started on `chosen`: each once, in order and
    /// the last one last.
    pub fn databases<'a>(&'a self, chosen: &'a str) -> Vec<&'a str> {
        let mut databases: Vec<&str> = self.databases.iter().map(String::as_str).collect();
        if databases.is_empty() || (self.runs_first && !databases.contains(&chosen)) {
            databases.insert(0, chosen);
        }
        databases
    }

    /// Fails unless `path` is still the file that was read.
    pub(super) fn check_unchanged(&self, path: &Path) -> Result<(), CoreError> {
        let found = std::fs::metadata(path).ok();
        if found.as_ref().map(Stamp::of) == self.stamp {
            return Ok(());
        }
        Err(CoreError::ScriptChanged(path.to_owned()))
    }
}

/// Reads `path` to its end, one line at a time.
pub(super) async fn read(path: &Path) -> Result<Script, CoreError> {
    // Taken before the first line, so a change while it is read counts too.
    let found = match tokio::fs::metadata(path).await {
        // `psql` itself says that it is missing.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Script {
                databases: Vec::new(),
                runs_first: false,
                stamp: None,
            });
        }
        // A pipe would give `psql` something else than what was read here.
        Ok(found) if !found.is_file() => {
            let message = format!("{} is not a file", path.display());
            return Err(std::io::Error::other(message).into());
        }
        found => found?,
    };
    let mut lines = BufReader::with_capacity(BUFFER, File::open(path).await?);
    let mut scanner = Scanner::default();
    let mut text = Vec::new();
    let mut line = 0;
    while lines.read_until(b'\n', &mut text).await? > 0 {
        line += 1;
        // `psql` would drop part of the line after it.
        if text.contains(&0) {
            let reason = "not text, so this is not a plain script".to_owned();
            return Err(CoreError::MalformedFile { line, reason });
        }
        let read = scanner.line(text.strip_suffix(b"\n").unwrap_or(&text));
        read.map_err(|command| CoreError::UnsafeScript { line, command })?;
        text.clear();
    }
    Ok(Script {
        databases: scanner.databases,
        runs_first: scanner.runs_first,
        stamp: Some(Stamp::of(&found)),
    })
}

/// What the next byte is part of.
#[derive(Debug, Default)]
enum Inside {
    #[default]
    Sql,
    /// `'…'`
    Plain,
    /// `e'…'`
    Escaped,
    /// `"…"`
    Name,
    /// `/* … */`, this deep.
    Comment(u32),
    /// With its delimiter, both `$` included.
    Dollar(Vec<u8>),
}

/// How far a statement is from being a `copy` that reads the lines after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Statement {
    #[default]
    Start,
    Copy,
    CopyFrom,
    CopyFromStdin,
    Create,
    Other,
}

#[derive(Debug, Default)]
struct Scanner {
    inside: Inside,
    statement: Statement,
    parentheses: u32,
    /// The blocks of data that come next.
    copies: u32,
    /// After `\restrict`, where `psql` stops at any command but `\unrestrict`.
    restricted: bool,
    /// `psql` may be reading the script otherwise than this.
    doubt: bool,
    /// Those connected to, each once and the last one last.
    databases: Vec<String>,
    /// A statement that may store something began before the first `\connect`.
    runs_first: bool,
}

impl Scanner {
    /// Fails with the command that is refused.
    fn line(&mut self, line: &[u8]) -> Result<(), String> {
        if self.copies > 0 {
            if matches!(line, b"\\." | b"\\.\r") {
                self.copies -= 1;
                return Ok(());
            }
        } else if matches!(self.inside, Inside::Sql) && line.starts_with(b"\\") {
            return self.command(line);
        } else if !(matches!(self.inside, Inside::Sql)
            && self.statement == Statement::Start
            && line.trim_ascii_end() == SEARCH_PATH)
        {
            // In some encodings it takes the byte after it along, a quote for instance.
            self.doubt |= !line.is_ascii();
            self.sql(line)?;
        }
        match self.doubt.then(|| hidden(line, self.restricted)).flatten() {
            Some(at) => Err(shown(&line[at..])),
            None => Ok(()),
        }
    }

    /// Takes a whole line only as `pg_dump` writes it.
    fn command(&mut self, line: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(line).unwrap_or_default().trim_end();
        let (name, argument) = text.split_once(' ').unwrap_or((text, ""));
        let is_key = !argument.is_empty() && argument.bytes().all(|b| b.is_ascii_alphanumeric());
        if name == "\\connect" {
            let database = database(argument).ok_or_else(|| shown(line))?;
            self.databases.retain(|known| known != database);
            self.databases.push(database.to_owned());
            return Ok(());
        }
        match name {
            "\\restrict" if is_key => self.restricted = !self.doubt,
            "\\unrestrict" if is_key => self.restricted = false,
            // Before the name of a database that is not ASCII.
            "\\encoding" if argument == "SQL_ASCII" => {}
            _ => return Err(shown(line)),
        }
        Ok(())
    }

    fn sql(&mut self, line: &[u8]) -> Result<(), String> {
        let mut at = 0;
        while at < line.len() {
            let rest = &line[at..];
            at += match &mut self.inside {
                Inside::Sql => self.token(rest)?,
                Inside::Plain => {
                    let end = find(rest, b"'");
                    // Whether this quote ends the string is a setting of the server.
                    self.doubt |= end.is_some_and(|end| rest[..end].ends_with(b"\\"));
                    self.leave(end, 1, rest)
                }
                Inside::Escaped => match rest {
                    [b'\\', _, ..] | [b'\'', b'\'', ..] => 2,
                    [b'\'', ..] => self.leave(Some(0), 1, rest),
                    _ => 1,
                },
                Inside::Name => self.leave(find(rest, b"\""), 1, rest),
                Inside::Comment(depth) => match rest {
                    [b'/', b'*', ..] => {
                        *depth += 1;
                        2
                    }
                    [b'*', b'/', ..] if *depth > 1 => {
                        *depth -= 1;
                        2
                    }
                    [b'*', b'/', ..] => self.leave(Some(0), 2, rest),
                    _ => 1,
                },
                Inside::Dollar(delimiter) => {
                    let (end, length) = (find(rest, delimiter), delimiter.len());
                    self.leave(end, length, rest)
                }
            };
        }
        Ok(())
    }

    /// Back to SQL after the delimiter at `end`, if the line has it. The length read.
    fn leave(&mut self, end: Option<usize>, delimiter: usize, rest: &[u8]) -> usize {
        let Some(end) = end else {
            return rest.len();
        };
        self.inside = Inside::Sql;
        end + delimiter
    }

    /// Reads what `rest` starts with, outside quotes, and returns its length.
    fn token(&mut self, rest: &[u8]) -> Result<usize, String> {
        let first = rest[0];
        if first.is_ascii_whitespace() || first == b'\x0b' {
            return Ok(1);
        }
        if rest.starts_with(b"--") {
            // The comment ends at a carriage return too.
            return Ok(find(rest, b"\r").unwrap_or(rest.len()));
        }
        if rest.starts_with(b"/*") {
            self.inside = Inside::Comment(1);
            return Ok(2);
        }
        if is_word(first) && !first.is_ascii_digit() {
            let word = &rest[..word_length(rest)];
            self.word(word);
            if word.eq_ignore_ascii_case(b"e") && rest.get(1) == Some(&b'\'') {
                self.symbol();
                self.inside = Inside::Escaped;
                return Ok(2);
            }
            return Ok(word.len());
        }
        if first == b';' && self.parentheses == 0 {
            self.copies += u32::from(self.statement == Statement::CopyFromStdin);
            self.statement = Statement::Start;
            return Ok(1);
        }
        self.symbol();
        match first {
            b'\\' => return Err(shown(rest)),
            b'\'' => self.inside = Inside::Plain,
            b'"' => self.inside = Inside::Name,
            b'(' => self.parentheses += 1,
            b')' => self.parentheses = self.parentheses.saturating_sub(1),
            b'$' => return Ok(self.dollar(rest)),
            b':' if rest.starts_with(b"::") => return Ok(2),
            // One of `psql`'s own variables, such as the database's name, takes its place.
            b':' => self.doubt |= rest.get(1).is_some_and(u8::is_ascii_uppercase),
            b'0'..=b'9' => {
                let length = word_length(rest);
                // Versions differ in where such a number ends.
                self.doubt |= rest[..length].contains(&b'$') || rest.get(length) == Some(&b'\'');
                return Ok(length);
            }
            _ => {}
        }
        Ok(1)
    }

    /// A parameter, or what opens a `$tag$` string.
    fn dollar(&mut self, rest: &[u8]) -> usize {
        let after = &rest[1..];
        let tag = after.iter().take_while(|&&b| is_word(b)).count();
        if after.first().is_some_and(u8::is_ascii_digit) {
            // Versions differ in where such a parameter ends.
            self.doubt |=
                !after[..tag].iter().all(u8::is_ascii_digit) || after.get(tag) == Some(&b'$');
            return 1 + tag;
        }
        if after.get(tag) != Some(&b'$') {
            return 1;
        }
        self.inside = Inside::Dollar(rest[..tag + 2].to_vec());
        tag + 2
    }

    fn word(&mut self, word: &[u8]) {
        let is = |name: &str| word.eq_ignore_ascii_case(name.as_bytes());
        // A `set` lasts no longer than the session.
        if !is("set") {
            self.begin();
        }
        self.statement = match self.statement {
            Statement::Start if is("copy") => Statement::Copy,
            Statement::Start if is("create") => Statement::Create,
            Statement::Copy if self.parentheses == 0 && is("from") => Statement::CopyFrom,
            // The server takes `stdout` for `stdin` here.
            Statement::CopyFrom if is("stdin") || is("stdout") => Statement::CopyFromStdin,
            Statement::Start | Statement::CopyFrom => Statement::Other,
            same => same,
        };
        // Newer versions of `psql` do not end the statement at a `;` in such a body.
        self.doubt |= self.statement == Statement::Create && is("begin");
    }

    /// Anything that is not a word.
    fn symbol(&mut self) {
        self.begin();
        if matches!(self.statement, Statement::Start | Statement::CopyFrom) {
            self.statement = Statement::Other;
        }
    }

    /// Notes what starts a statement while still in the database `psql` was started on.
    fn begin(&mut self) {
        self.runs_first |= self.statement == Statement::Start && self.databases.is_empty();
    }
}

/// Where `line` has a dangerous command, whatever is around it.
fn hidden(line: &[u8], restricted: bool) -> Option<usize> {
    let backslashes = line.iter().enumerate().filter(|(_, b)| **b == b'\\');
    backslashes.map(|(at, _)| at).find(|&at| {
        let before = &line[..at];
        let run = before.iter().rev().take_while(|b| **b == b'\\').count();
        // The second of a pair begins nothing, unless the first is part of a character.
        let begins = run.is_multiple_of(2) || !before[at.saturating_sub(4)..].is_ascii();
        let rest = &line[at + 1..];
        let name = command_name(rest);
        let dangerous = if restricted {
            name == b"unrestrict"
        } else if matches!(name, b"w" | b"s") && rest.get(1) == Some(&b'\\') {
            // As in a regular expression: without a file's name neither writes one.
            false
        } else {
            DANGEROUS.iter().any(|command| command.as_bytes() == name)
                || (rest.contains(&b'`') && !is_unknown(name))
        };
        begins && dangerous
    })
}

/// Whether `psql` stops at `name`, as it does at an escape of `copy` data and what follows
/// it, before it runs what the line has between backticks.
fn is_unknown(name: &[u8]) -> bool {
    let commands: [&[u8]; 5] = [b"f", b"r", b"reset", b"t", b"timing"];
    let unlike = |b: &u8| b"bfnrtvN".contains(b) || !(b.is_ascii_alphabetic() || *b == b'?');
    name.first().is_none_or(unlike) && !commands.contains(&name)
}

/// A command's name ends at a space or a backslash.
fn command_name(rest: &[u8]) -> &[u8] {
    let ends = |b: &u8| b.is_ascii_whitespace() || matches!(b, b'\x0b' | b'\\');
    &rest[..rest.iter().position(ends).unwrap_or(rest.len())]
}

/// The command `text` starts with, to be told.
fn shown(text: &[u8]) -> String {
    let name = String::from_utf8_lossy(command_name(&text[1..]));
    format!("\\{}", name.chars().take(SHOWN).collect::<String>())
}

/// The database `\connect` goes to, as `psql` reads its name: it takes quotes off and keeps
/// the case of a name without them. `None` unless the argument is only a database, as
/// `pg_dump` names it. Another server would be handed the password.
fn database(argument: &str) -> Option<&str> {
    let unquoted = argument
        .strip_prefix('"')
        .and_then(|name| name.strip_suffix('"'))
        .unwrap_or(argument);
    let simple = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.');
    if !unquoted.is_empty() && unquoted.chars().all(simple) {
        return Some(unquoted);
    }
    argument
        .strip_prefix("-reuse-previous=on \"dbname='")
        .and_then(|name| name.strip_suffix("'\""))
        // An empty one would stay in the database before it.
        .filter(|name| !name.is_empty() && !name.contains(['\'', '"', '\\']))
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii()
}

fn word_length(rest: &[u8]) -> usize {
    let part = |b: &&u8| is_word(**b) || **b == b'$';
    rest.iter().take_while(part).count()
}

fn find(text: &[u8], wanted: &[u8]) -> Option<usize> {
    text.windows(wanted.len()).position(|part| part == wanted)
}

#[cfg(test)]
mod tests;
