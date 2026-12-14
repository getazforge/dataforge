//! Named parameters (`:name`) in a statement, rewritten as PostgreSQL placeholders so
//! their values are bound by the server and never spliced into the SQL text.

use crate::lexer::{Token, TokenKind, tokenize};

/// A statement whose `:name` parameters became `$1`, `$2`, ...
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholders {
    pub text: String,
    /// Parameter names in placeholder order: `names[0]` is bound to `$1`. A name used
    /// twice keeps its first placeholder.
    pub names: Vec<String>,
}

/// Rewrites every `:name` outside strings, comments and quoted identifiers. A `::type`
/// cast is not a parameter.
pub fn placeholders(sql: &str) -> Placeholders {
    let tokens = tokenize(sql);
    let mut text = String::with_capacity(sql.len());
    let mut names: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let previous = i.checked_sub(1).map(|p| &tokens[p]);
        match tokens.get(i + 1) {
            Some(name) if is_parameter(sql, previous, token, name) => {
                let name = name.text(sql);
                let index = match names.iter().position(|n| n == name) {
                    Some(index) => index,
                    None => {
                        names.push(name.to_owned());
                        names.len() - 1
                    }
                };
                text.push_str(&format!("${}", index + 1));
                i += 2;
            }
            _ => {
                text.push_str(token.text(sql));
                i += 1;
            }
        }
    }
    Placeholders { text, names }
}

/// `:` immediately followed by a word, and not the second colon of `::`.
fn is_parameter(sql: &str, previous: Option<&Token>, colon: &Token, name: &Token) -> bool {
    let is_colon = |t: &Token| t.kind == TokenKind::Symbol && t.text(sql) == ":";
    is_colon(colon)
        && !previous.is_some_and(is_colon)
        && name.kind == TokenKind::Word
        && name.span.start == colon.span.end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_names_in_order_and_reuses_repeated_ones() {
        let p = placeholders("select * from t where a = :a and b = :b or a = :a");
        assert_eq!(p.text, "select * from t where a = $1 and b = $2 or a = $1");
        assert_eq!(p.names, vec!["a", "b"]);
    }

    #[test]
    fn leaves_casts_strings_and_comments_alone() {
        let sql = "select ':x', \":y\", 1::int -- :z\n, :w";
        let p = placeholders(sql);
        assert_eq!(p.text, "select ':x', \":y\", 1::int -- :z\n, $1");
        assert_eq!(p.names, vec!["w"]);
    }

    #[test]
    fn a_statement_without_parameters_is_unchanged() {
        let p = placeholders("select 1");
        assert_eq!(p.text, "select 1");
        assert!(p.names.is_empty());
    }
}
