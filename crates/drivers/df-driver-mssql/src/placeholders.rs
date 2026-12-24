//! Rewrites the `?` and `:name` placeholders the other drivers accept as the `@P1`...
//! that SQL Server binds. `df-sql`'s lexer reads PostgreSQL, where brackets do not quote
//! and dollars do, so T-SQL is scanned here.

use df_driver_api::{DriverError, ErrorKind, Param};

/// A statement ready to send, with the values of its `@P` placeholders in order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Statement {
    pub(crate) sql: String,
    pub(crate) values: Vec<Param>,
}

enum Slot<'a> {
    Positional,
    Named(&'a str),
}

/// Binds `params` to the placeholders outside strings, comments and quoted identifiers;
/// a name used twice takes one value. NULL is written as `null`: it has no type, and a
/// parameter would declare one that `varbinary` columns refuse.
pub(crate) fn rewrite(sql: &str, params: &[Option<Param>]) -> Result<Statement, DriverError> {
    let found = find(sql);
    let mut names: Vec<&str> = Vec::new();
    let mut positional = 0;
    // For each placeholder, the value it takes.
    let slots: Vec<usize> = found
        .iter()
        .map(|(_, slot)| match slot {
            Slot::Positional => {
                positional += 1;
                positional - 1
            }
            Slot::Named(name) => names.iter().position(|n| n == name).unwrap_or_else(|| {
                names.push(name);
                names.len() - 1
            }),
        })
        .collect();
    if positional > 0 && !names.is_empty() {
        return Err(refused("`?` and `:name` placeholders cannot be mixed"));
    }
    let required = positional + names.len();
    if required != params.len() {
        return Err(refused(format!(
            "the statement takes {required} values and {} were given",
            params.len()
        )));
    }

    let mut values = Vec::new();
    let written: Vec<String> = params
        .iter()
        .map(|param| match param {
            Some(value) => {
                values.push(value.clone());
                format!("@P{}", values.len())
            }
            None => "null".to_owned(),
        })
        .collect();
    let mut text = String::with_capacity(sql.len());
    let mut copied = 0;
    for ((span, _), slot) in found.iter().zip(slots) {
        text.push_str(&sql[copied..span.0]);
        text.push_str(&written[slot]);
        copied = span.1;
    }
    text.push_str(&sql[copied..]);
    Ok(Statement { sql: text, values })
}

fn refused(message: impl Into<String>) -> DriverError {
    DriverError::new(ErrorKind::Server, message)
}

/// The byte range and kind of every placeholder. Every delimiter is ASCII, so scanning
/// bytes never splits a character.
fn find(sql: &str) -> Vec<((usize, usize), Slot<'_>)> {
    let bytes = sql.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    // Past the next `end` at or after `from`, or the end of the text.
    let past = |from: usize, end: u8| {
        bytes[from..]
            .iter()
            .position(|&b| b == end)
            .map_or(bytes.len(), |i| from + i + 1)
    };
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        i = match bytes[i] {
            // A doubled quote closes and reopens, so it needs no case of its own.
            quote @ (b'\'' | b'"') => past(i + 1, quote),
            b'[' => {
                let mut end = past(i + 1, b']');
                while at(end) == b']' {
                    end = past(end + 1, b']');
                }
                end
            }
            b'-' if at(i + 1) == b'-' => past(i, b'\n'),
            b'/' if at(i + 1) == b'*' => past_comment(bytes, i),
            b'?' => {
                found.push(((i, i + 1), Slot::Positional));
                i + 1
            }
            // Not the second colon of `::`, as in `geography::Point`.
            b':' if i.checked_sub(1).is_none_or(|p| bytes[p] != b':') => {
                let name: usize = sql[i + 1..]
                    .chars()
                    .take_while(|&c| c.is_alphanumeric() || c == '_')
                    .map(char::len_utf8)
                    .sum();
                let end = i + 1 + name;
                if name > 0 && !at(i + 1).is_ascii_digit() {
                    found.push(((i, end), Slot::Named(&sql[i + 1..end])));
                }
                end
            }
            _ => i + 1,
        };
    }
    found
}

/// Past the block comment that opens at `start`; T-SQL's block comments nest.
fn past_comment(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0;
    let mut i = start;
    while i + 1 < bytes.len() {
        match (bytes[i], bytes[i + 1]) {
            (b'/', b'*') => depth += 1,
            (b'*', b'/') => depth -= 1,
            _ => {
                i += 1;
                continue;
            }
        }
        i += 2;
        if depth == 0 {
            return i;
        }
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Option<Param> {
        Some(Param::Text(value.to_owned()))
    }

    fn rewritten(sql: &str, params: &[Option<Param>]) -> String {
        rewrite(sql, params).map_or_else(|e| e.message, |s| s.sql)
    }

    #[test]
    fn numbers_question_marks_and_names() {
        let two = [text("1"), text("2")];
        assert_eq!(rewritten("a = ? and b = ?", &two), "a = @P1 and b = @P2");
        assert_eq!(
            rewritten("a = :a and b = :año or c = :a", &two),
            "a = @P1 and b = @P2 or c = @P1"
        );
    }

    #[test]
    fn writes_null_and_keeps_only_the_other_values() {
        let bytes = Some(Param::Bytes(vec![1]));
        let statement = rewrite("values (?, ?, ?)", &[None, bytes, text("x")]);
        let expected = Statement {
            sql: "values (null, @P1, @P2)".to_owned(),
            values: vec![Param::Bytes(vec![1]), Param::Text("x".to_owned())],
        };
        assert_eq!(statement, Ok(expected));
    }

    #[test]
    fn leaves_quoted_text_comments_and_double_colons_alone() {
        let sql = "select ':a', 'it''s ?', \"?\", [?:b], [x]]:c], 1 -- ?\n\
                   /* ? /* :d */ ? */, geography::Point(1, 2, 4326), '$$', $1";
        assert_eq!(rewritten(sql, &[]), sql);
        assert_eq!(
            rewritten("[it's] = ? -- x", &[text("1")]),
            "[it's] = @P1 -- x"
        );
    }

    #[test]
    fn unterminated_quotes_and_comments_run_to_the_end() {
        for sql in ["'?", "[?", "/* ?", "-- ?", "\"?"] {
            assert_eq!(rewritten(sql, &[]), sql);
        }
    }

    #[test]
    fn refuses_a_count_that_does_not_fit_and_mixed_placeholders() {
        for (sql, params) in [
            ("select ?", vec![]),
            ("select 1", vec![text("1")]),
            ("select :a, :b", vec![text("1")]),
            ("select ?, :a", vec![text("1"), text("2")]),
        ] {
            let kind = rewrite(sql, &params).err().map(|e| e.kind);
            assert_eq!(kind, Some(ErrorKind::Server), "{sql}");
        }
    }
}
