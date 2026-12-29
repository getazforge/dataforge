//! Redis command lines: one command per line, its words quoted as `redis-cli` reads them.

use std::borrow::Cow;

use crate::Statement;

/// Why a line is not a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unbalanced quotes")]
pub struct UnbalancedQuotes;

/// The commands of `script`: each line that is not blank.
pub fn split(script: &str) -> Vec<Statement<'_>> {
    let mut start = 0;
    let mut commands = Vec::new();
    for line in script.split_inclusive('\n') {
        let text = line.trim();
        if !text.is_empty() {
            let from = start + line.len() - line.trim_start().len();
            commands.push(Statement {
                span: from..from + text.len(),
                text,
            });
        }
        start += line.len();
    }
    commands
}

/// The command a console runs for a caret at byte `offset`: the one of its line, or none
/// on a blank line.
pub fn line_at(script: &str, offset: usize) -> Option<Statement<'_>> {
    let start = script.get(..offset)?.rfind('\n').map_or(0, |at| at + 1);
    let end = script[offset..]
        .find('\n')
        .map_or(script.len(), |at| offset + at);
    split(script)
        .into_iter()
        .find(|command| command.span.start >= start && command.span.end <= end)
}

/// The words of a command. Double quotes take the escapes `\n`, `\r`, `\t`, `\b`, `\a` and
/// `\xHH`, and a backslash before anything else stands for it; single quotes take only
/// `\'`. A closing quote ends its word, so a blank or the end has to follow.
pub fn words(line: &str) -> Result<Vec<Vec<u8>>, UnbalancedQuotes> {
    let mut words = Vec::new();
    let mut rest = line.as_bytes();
    loop {
        rest = rest.trim_ascii_start();
        if rest.is_empty() {
            return Ok(words);
        }
        let (word, after) = word(rest)?;
        words.push(word);
        rest = after;
    }
}

/// The first word of `text`, which starts with one, and what follows it.
fn word(mut text: &[u8]) -> Result<(Vec<u8>, &[u8]), UnbalancedQuotes> {
    let mut word = Vec::new();
    while let Some((&byte, after)) = text.split_first() {
        match byte {
            b'"' | b'\'' => {
                let after = quoted(byte, after, &mut word)?;
                return match after.first() {
                    Some(next) if !next.is_ascii_whitespace() => Err(UnbalancedQuotes),
                    _ => Ok((word, after)),
                };
            }
            _ if byte.is_ascii_whitespace() => break,
            _ => word.push(byte),
        }
        text = after;
    }
    Ok((word, text))
}

/// Reads up to the closing `quote` into `word`; what follows it.
fn quoted<'a>(
    quote: u8,
    mut text: &'a [u8],
    word: &mut Vec<u8>,
) -> Result<&'a [u8], UnbalancedQuotes> {
    loop {
        text = match text {
            [] => return Err(UnbalancedQuotes),
            [end, after @ ..] if *end == quote => return Ok(after),
            [b'\\', b'x', high, low, after @ ..]
                if quote == b'"' && high.is_ascii_hexdigit() && low.is_ascii_hexdigit() =>
            {
                word.push(hex(*high) << 4 | hex(*low));
                after
            }
            [b'\\', escaped, after @ ..] if quote == b'"' => {
                word.push(match escaped {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 0x08,
                    b'a' => 0x07,
                    other => *other,
                });
                after
            }
            [b'\\', b'\'', after @ ..] if quote == b'\'' => {
                word.push(b'\'');
                after
            }
            [byte, after @ ..] => {
                word.push(*byte);
                after
            }
        };
    }
}

/// The value of an ASCII hex digit.
fn hex(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        _ => (digit | 0x20) - b'a' + 10,
    }
}

/// The line [`words`] reads back as `words`, quoted only where it has to be.
pub fn join<W: AsRef<[u8]>>(words: &[W]) -> String {
    let words: Vec<_> = words.iter().map(|word| quote(word.as_ref())).collect();
    words.join(" ")
}

fn quote(word: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(word) {
        Ok(text) if !text.is_empty() && !text.contains(needs_quotes) => Cow::Borrowed(text),
        _ => Cow::Owned(format!("\"{}\"", escape(word, true))),
    }
}

fn needs_quotes(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'')
}

/// `bytes` as text to show: as they are when they are text, and otherwise with `\xHH` for
/// each byte that is not.
pub fn shown(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => Cow::Owned(escape(bytes, false)),
    }
}

/// `quoted` also escapes what cannot stand inside double quotes on one line.
fn escape(bytes: &[u8], quoted: bool) -> String {
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '"' | '\\' if quoted => text.extend(['\\', c]),
                '\n' if quoted => text.push_str("\\n"),
                '\r' if quoted => text.push_str("\\r"),
                '\t' if quoted => text.push_str("\\t"),
                c if quoted && c.is_ascii_control() => {
                    text.push_str(&format!("\\x{:02x}", u32::from(c)));
                }
                c => text.push(c),
            }
        }
        for byte in chunk.invalid() {
            text.push_str(&format!("\\x{byte:02x}"));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<String> {
        words(line)
            .unwrap()
            .into_iter()
            .map(|word| String::from_utf8(word).unwrap())
            .collect()
    }

    #[test]
    fn each_line_that_is_not_blank_is_a_command() {
        let script = "SET a 1; \r\n\n  GET a\nEVAL \"return ';'\" 0";
        let found: Vec<&str> = split(script).iter().map(|c| c.text).collect();
        assert_eq!(found, ["SET a 1;", "GET a", "EVAL \"return ';'\" 0"]);
        for command in split(script) {
            assert_eq!(&script[command.span.clone()], command.text);
        }
    }

    #[test]
    fn a_caret_runs_its_own_line() {
        let script = "GET a\n\n  GET b";
        let at = |offset| line_at(script, offset).map(|command| command.text);
        assert_eq!(at(0), Some("GET a"));
        assert_eq!(at(5), Some("GET a"));
        assert_eq!(at(6), None);
        assert_eq!(at(7), Some("GET b"));
        assert_eq!(at(script.len()), Some("GET b"));
        assert_eq!(at(script.len() + 1), None);
    }

    #[test]
    fn words_are_quoted_as_in_redis_cli() {
        assert_eq!(texts("  SET  a\t1 "), ["SET", "a", "1"]);
        assert_eq!(texts(r#"SET a "b c\n\"d\"""#), ["SET", "a", "b c\n\"d\""]);
        assert_eq!(texts(r"SET a 'b\n\'c'"), ["SET", "a", r"b\n'c"]);
        assert_eq!(texts(r#"SET "" '' a\n"#), ["SET", "", "", r"a\n"]);
        assert_eq!(
            words(r#""\xff\x0A\xzz""#),
            Ok(vec![b"\xff\nxzz".to_vec()]),
            "only two hex digits make a byte"
        );
    }

    #[test]
    fn a_quote_left_open_or_not_followed_by_a_blank_is_refused() {
        for line in [r#"GET "a"#, "GET 'a", r#"GET "a"b"#, r#"GET "a\""#] {
            assert_eq!(words(line), Err(UnbalancedQuotes), "{line}");
        }
    }

    #[test]
    fn joined_words_read_back_as_they_were() {
        let line = join(&["HSET", "cf:edit", "name", "after"]);
        assert_eq!(line, "HSET cf:edit name after");
        let tricky: [&[u8]; 7] = [
            b"",
            b"a b",
            b"it's",
            b"say \"hi\"\\",
            b"\xff\x00\r\n\t",
            "ñ\u{a0}".as_bytes(),
            br"C:\new",
        ];
        let joined = join(&tricky);
        assert_eq!(joined.lines().count(), 1);
        assert_eq!(words(&joined), Ok(tricky.map(<[u8]>::to_vec).to_vec()));
    }

    #[test]
    fn bytes_that_are_no_text_are_shown_escaped() {
        assert_eq!(shown("ñ\n\"".as_bytes()), "ñ\n\"");
        assert_eq!(shown(b"a\xff\x00"), "a\\xff\0");
    }
}
