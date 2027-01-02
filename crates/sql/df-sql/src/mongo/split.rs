//! Where a script's expressions are. One ends at `;`, or at the end of a line unless
//! brackets are open or the next line goes on with `.`.

use super::lexer::{Kind, Lexer};
use crate::Statement;

pub fn split(script: &str) -> Vec<Statement<'_>> {
    let mut lexer = Lexer::new(script);
    let mut statements = Vec::new();
    let mut start = None;
    let mut end = 0;
    let mut depth = 0_usize;
    let mut after_dot = false;
    loop {
        let token = match lexer.next() {
            Ok(Some(token)) => token,
            Ok(None) => break,
            // What cannot be read belongs to one statement, whose run reports it.
            Err(_) => {
                start = start.or_else(|| {
                    let rest = &script[end..];
                    Some(end + rest.len() - rest.trim_start().len())
                });
                end = script.trim_end().len();
                break;
            }
        };
        let dot = token.kind == Kind::Symbol('.');
        let new_line = script[end..token.span.start].contains('\n');
        if depth == 0 && new_line && !dot && !after_dot {
            push(&mut statements, script, start.take(), end);
        }
        match token.kind {
            Kind::Symbol(';') if depth == 0 => {
                push(&mut statements, script, start.take(), end);
                end = token.span.end;
                continue;
            }
            Kind::Symbol('(' | '[' | '{') => depth += 1,
            Kind::Symbol(')' | ']' | '}') => depth = depth.saturating_sub(1),
            _ => {}
        }
        after_dot = dot;
        start = start.or(Some(token.span.start));
        end = token.span.end;
    }
    push(&mut statements, script, start, end);
    statements
}

fn push<'a>(
    statements: &mut Vec<Statement<'a>>,
    script: &'a str,
    start: Option<usize>,
    end: usize,
) {
    if let Some(start) = start {
        statements.push(Statement {
            span: start..end,
            text: &script[start..end],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(script: &str) -> Vec<&str> {
        split(script).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn a_line_ends_a_statement_unless_it_goes_on() {
        assert_eq!(
            texts("db.a.find()\ndb.b.find({\n  x: 1\n})\n  .limit(5); db.c.\nfind()\n\n"),
            [
                "db.a.find()",
                "db.b.find({\n  x: 1\n})\n  .limit(5)",
                "db.c.\nfind()"
            ]
        );
    }

    #[test]
    fn strings_and_comments_end_nothing() {
        assert_eq!(
            texts("// first; one\ndb.a.find({x: \";\\n}\"}) /* ; */\n;;\n"),
            ["db.a.find({x: \";\\n}\"})"]
        );
        assert!(texts(" \n// nothing").is_empty());
    }

    #[test]
    fn what_cannot_be_read_is_the_last_statement() {
        assert_eq!(
            texts("db.a.find()\ndb.b.find({x: \"a)\n"),
            ["db.a.find()", "db.b.find({x: \"a)"]
        );
        assert_eq!(texts("db.a.find()\n  # b\n"), ["db.a.find()\n  # b"]);
        assert_eq!(texts("  # b\n"), ["# b"]);
    }
}
