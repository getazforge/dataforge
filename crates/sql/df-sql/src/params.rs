//! Named parameters (`:name`) in a statement, rewritten as the placeholders its engine
//! binds, so values never become part of the SQL text.

use crate::Dialect;
use crate::lexer::{Token, TokenKind, tokenize, tokenize_as};

/// A statement whose `:name` parameters became placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholders {
    pub text: String,
    /// Parameter names in the order their values are bound. Where placeholders are
    /// numbered a name used twice appears once; otherwise once per use.
    pub names: Vec<String>,
}

/// The placeholder for the `number`th value, from 1. MySQL's take no number, and SQL
/// Server's driver numbers them.
pub fn placeholder(dialect: Dialect, number: usize) -> String {
    match dialect {
        Dialect::Postgres => format!("${number}"),
        Dialect::Sqlite => format!("?{number}"),
        Dialect::MySql | Dialect::SqlServer => "?".to_owned(),
    }
}

/// Rewrites every `:name` outside strings, comments and quoted identifiers. A `::type`
/// cast, a time and the bounds of an array slice are not parameters. A placeholder is
/// padded to the length of the name it replaces, so that the position of a server's
/// error is the same in both texts.
pub fn placeholders(dialect: Dialect, sql: &str) -> Placeholders {
    let tokens = tokenize_as(dialect, sql);
    let numbered = matches!(dialect, Dialect::Postgres | Dialect::Sqlite);
    let mut text = String::with_capacity(sql.len());
    let mut names: Vec<String> = Vec::new();
    // For each open bracket, whether it subscripts an array, where `:` cuts a slice.
    let mut brackets: Vec<bool> = Vec::new();
    let mut significant: Option<&Token> = None;
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        let previous = i.checked_sub(1).map(|p| &tokens[p]);
        let name = tokens.get(i + 1).filter(|name| {
            brackets.last() != Some(&true) && is_parameter(sql, previous, token, name)
        });
        if let Some(name) = name {
            significant = Some(name);
            let name = name.text(sql);
            let known = names.iter().position(|n| n == name).filter(|_| numbered);
            let index = known.unwrap_or_else(|| {
                names.push(name.to_owned());
                names.len() - 1
            });
            let width = name.chars().count() + 1;
            let written = placeholder(dialect, index + 1);
            text.push_str(&format!("{written:<width$}"));
            i += 2;
            continue;
        }
        match token.text(sql) {
            "(" => brackets.push(false),
            "[" => brackets.push(significant.is_some_and(|t| is_subscripted(sql, t))),
            ")" | "]" => {
                brackets.pop();
            }
            _ => {}
        }
        if !token.kind.is_trivia() {
            significant = Some(token);
        }
        text.push_str(token.text(sql));
        i += 1;
    }
    Placeholders { text, names }
}

/// The names of the parameters of `sql`, each once, in the order they first appear.
pub fn parameters(dialect: Dialect, sql: &str) -> Vec<String> {
    let mut names = placeholders(dialect, sql).names;
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

/// Whether a `:name` stands alone in a command or an expression of an engine that binds
/// nothing, where a colon is also part of key names and objects. `after` lists what may
/// come before it, blanks aside; empty for anything.
pub fn has_lone_parameter(text: &str, after: &[&str]) -> bool {
    let tokens = tokenize(text);
    tokens.windows(2).enumerate().any(|(i, pair)| {
        let previous = i.checked_sub(1).map(|p| &tokens[p]);
        let before = tokens[..i].iter().rev().find(|t| !t.kind.is_trivia());
        is_parameter(text, previous, &pair[0], &pair[1])
            && match after {
                [] => previous.is_none_or(|t| t.kind.is_trivia()),
                _ => before.is_some_and(|t| after.contains(&t.text(text))),
            }
    })
}

/// Whether a `[` after `token` subscripts it; `array[` builds an array instead.
fn is_subscripted(sql: &str, token: &Token) -> bool {
    match token.kind {
        TokenKind::Word => !token.text(sql).eq_ignore_ascii_case("array"),
        TokenKind::QuotedIdent | TokenKind::CloseParen => true,
        _ => token.text(sql) == "]",
    }
}

/// `:` immediately followed by a word, and neither the second colon of `::` nor stuck
/// to what comes before it, as in a slice or a label.
fn is_parameter(sql: &str, previous: Option<&Token>, colon: &Token, name: &Token) -> bool {
    let stuck = |t: &Token| {
        matches!(
            t.kind,
            TokenKind::Word | TokenKind::Number | TokenKind::QuotedIdent | TokenKind::CloseParen
        ) || matches!(t.text(sql), ":" | "]")
    };
    colon.text(sql) == ":"
        && !previous.is_some_and(stuck)
        && name.kind == TokenKind::Word
        && name.span.start == colon.span.end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn postgres(sql: &str) -> Placeholders {
        placeholders(Dialect::Postgres, sql)
    }

    #[test]
    fn rewrites_names_in_order_and_reuses_repeated_ones() {
        let p = postgres("select * from t where a = :a and b = :b or a = :a");
        assert_eq!(p.text, "select * from t where a = $1 and b = $2 or a = $1");
        assert_eq!(p.names, vec!["a", "b"]);
    }

    #[test]
    fn leaves_casts_strings_and_comments_alone() {
        let sql = "select ':x', \":y\", 1::int, :v::text, 10:30 -- :z\n, /* :c */ :w";
        let p = postgres(sql);
        assert_eq!(
            p.text,
            "select ':x', \":y\", 1::int, $1::text, 10:30 -- :z\n, /* :c */ $2"
        );
        assert_eq!(p.names, vec!["v", "w"]);
    }

    #[test]
    fn a_slice_is_not_a_parameter_and_an_array_of_them_is() {
        let slices = "select a[lo:hi], a[:hi], f(x)[ :n], a[1][:n] from t";
        assert_eq!(postgres(slices).text, slices);
        let built = parameters(Dialect::Postgres, "select array[:a, :b], a[(:i)]");
        assert_eq!(built, ["a", "b", "i"]);
    }

    #[test]
    fn each_dialect_writes_its_own_placeholders_as_long_as_the_names() {
        let sql = "select :id, :name, :id";
        for (dialect, text, names) in [
            (
                Dialect::Sqlite,
                "select ?1 , ?2   , ?1 ",
                &["id", "name"][..],
            ),
            (
                Dialect::MySql,
                "select ?  , ?    , ?  ",
                &["id", "name", "id"],
            ),
            (
                Dialect::SqlServer,
                "select ?  , ?    , ?  ",
                &["id", "name", "id"],
            ),
        ] {
            let p = placeholders(dialect, sql);
            assert_eq!(
                (p.text.as_str(), p.names),
                (
                    text,
                    names.to_vec().iter().map(ToString::to_string).collect()
                )
            );
            assert_eq!(parameters(dialect, sql), ["id", "name"]);
        }
    }

    #[test]
    fn a_dialect_quotes_and_comments_hide_names() {
        assert!(parameters(Dialect::MySql, "select `:a`, 'it\\'s :b' # :c").is_empty());
        assert!(parameters(Dialect::SqlServer, "select [:a], geography::Point").is_empty());
    }

    #[test]
    fn a_lone_name_is_told_from_a_key_and_an_object() {
        assert!(has_lone_parameter("GET :id", &[]));
        assert!(!has_lone_parameter("GET user:id \":x\"", &[]));
        let after = [":", "(", "[", ","];
        assert!(has_lone_parameter("db.a.find({b: :b})", &after));
        assert!(!has_lone_parameter(
            "db.a.find({b :true, c: \":c\"})",
            &after
        ));
    }

    #[test]
    fn a_statement_without_parameters_is_unchanged() {
        let p = postgres("select 1");
        assert_eq!(p.text, "select 1");
        assert!(p.names.is_empty());
    }
}
