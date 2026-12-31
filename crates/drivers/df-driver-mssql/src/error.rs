use df_driver_api::{DriverError, ErrorKind, character_position, line};
use tiberius::error::Error;

/// From this severity on, the server ends the connection.
const FATAL_SEVERITY: u8 = 20;
/// `Incorrect syntax near 'x'.` and `Incorrect syntax near the keyword 'x'.`
const SYNTAX_ERRORS: [&str; 2] = ["102", KEYWORD_ERROR];
const KEYWORD_ERROR: &str = "156";

/// Keeps the server's error number as the code.
pub(crate) fn from_tiberius(err: Error) -> DriverError {
    match err {
        Error::Server(server) => DriverError {
            code: Some(server.code().to_string()),
            detail: Some(format!(
                "severity {}, state {}, line {}",
                server.class(),
                server.state(),
                server.line()
            )),
            ..DriverError::new(
                if server.class() >= FATAL_SEVERITY {
                    ErrorKind::Connection
                } else {
                    ErrorKind::Server
                },
                server.message(),
            )
        },
        // A value the client could not read or send.
        e @ (Error::Conversion(_) | Error::Encoding(_) | Error::Utf8 | Error::Utf16) => {
            DriverError::new(ErrorKind::Server, e.to_string())
        }
        other => DriverError::new(ErrorKind::Connection, other.to_string()),
    }
}

/// Adds to a syntax error of `sql` where it is in it.
pub(crate) fn locate(mut error: DriverError, sql: &str) -> DriverError {
    let code = error.code.as_deref().unwrap_or_default();
    if SYNTAX_ERRORS.contains(&code) {
        // [`from_tiberius`] ends the detail with the line.
        let number = error.detail.as_deref().and_then(|detail| {
            let (_, number) = detail.rsplit_once("line ")?;
            number.parse().ok()
        });
        let keyword = code == KEYWORD_ERROR;
        error.position = number.and_then(|number| position(sql, &error.message, number, keyword));
    }
    error
}

/// Where the token the message quotes first stands by itself on the `number`th line.
/// Keywords are matched in any case.
fn position(sql: &str, message: &str, number: u32, keyword: bool) -> Option<u32> {
    let (token, _) = message.split_once('\'')?.1.rsplit_once('\'')?;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
    let starts_word = token.chars().next().is_some_and(is_word);
    let ends_word = token.chars().next_back().is_some_and(is_word);
    if token.is_empty() {
        return None;
    }
    let (start, text) = line(sql, number)?;
    let (at, _) = text.char_indices().find(|&(at, _)| {
        let end = at + token.len();
        let same = text.get(at..end).is_some_and(|found| match keyword {
            true => found.eq_ignore_ascii_case(token),
            false => found == token,
        });
        // `t` is not the end of `select`.
        same && !(starts_word && text[..at].ends_with(is_word))
            && !(ends_word && text[end..].starts_with(is_word))
    })?;
    character_position(sql, start + at)
}

/// [`from_tiberius`] while opening a connection, where a refusal by the server (a failed
/// login, an unknown database) means there is no connection.
pub(crate) fn from_connect(err: Error) -> DriverError {
    let mut error = from_tiberius(err);
    error.kind = ErrorKind::Connection;
    // What follows a refused certificate is advice about tiberius's own API.
    if let Some(end) = error.message.find(" To connect anyway you can:") {
        error.message.truncate(end);
    }
    error
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection is closed")
}

pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the statement was cancelled")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(token: &str) -> String {
        format!("Incorrect syntax near '{token}'.")
    }

    #[test]
    fn finds_the_token_on_its_line() {
        let cases = [
            ("select * fron t", "fron", 1, Some(10)),
            ("select 1\nfrom t\nwhere where", "where", 3, Some(17)),
            ("select 'ñ' x y", "y", 1, Some(14)),
            ("select 1\r\nfrom t\r\nx y", "y", 3, Some(21)),
            // Not the end of `select`, and the first of two.
            ("select t t", "t", 1, Some(8)),
            ("select (", "(", 1, Some(8)),
            ("select 1\nfrom t", "select", 2, None),
            ("select 1", "from", 1, None),
            ("select 1", "1", 2, None),
            ("select 1", "", 1, None),
        ];
        for (sql, token, number, expected) in cases {
            let found = position(sql, &near(token), number, false);
            assert_eq!(found, expected, "{sql}");
        }
    }

    #[test]
    fn matches_only_keywords_in_any_case() {
        let message = "Incorrect syntax near the keyword 'from'.";
        assert_eq!(position("select FROM", message, 1, true), Some(8));
        assert_eq!(position("select FROM", &near("from"), 1, false), None);
    }

    #[test]
    fn locates_only_syntax_errors_with_a_token() {
        let located = |code: &str, message: String| {
            let error = DriverError {
                code: Some(code.to_owned()),
                detail: Some("severity 15, state 1, line 2".to_owned()),
                ..DriverError::new(ErrorKind::Server, message)
            };
            locate(error, "select\nfron").position
        };
        assert_eq!(located("102", near("fron")), Some(8));
        assert_eq!(located("208", near("fron")), None);
        assert_eq!(located("102", "Incorrect syntax.".to_owned()), None);
    }

    #[test]
    fn a_refused_certificate_says_nothing_of_the_library() {
        let refusal = "certificate rejected. To connect anyway you can: (1) `Config::trust_cert()`";
        let err = from_connect(Error::Tls(refusal.to_owned()));
        assert!(
            err.message.ends_with("certificate rejected."),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_broken_exchange_is_a_connection_error() {
        let err = from_tiberius(Error::Protocol("invalid token type 0".into()));
        assert_eq!(err.kind, ErrorKind::Connection);
    }
}
