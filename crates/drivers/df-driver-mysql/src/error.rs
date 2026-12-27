use df_driver_api::{DriverError, ErrorKind, character_position, line};
use mysql_async::{DriverError as ClientError, Error};

/// `ER_QUERY_INTERRUPTED`: the statement was stopped by `KILL QUERY`.
const QUERY_INTERRUPTED: u16 = 1317;
/// `ER_PARSE_ERROR` and `ER_SYNTAX_ERROR`.
const SYNTAX_ERRORS: [u16; 2] = [1064, 1149];
/// How many bytes of the statement a syntax error quotes at most.
const QUOTED_BYTES: usize = 80;
/// What a character cut in half at the end of a quote can take of those.
const CUT_BYTES: usize = 4;

/// Keeps the server's error number as the code and its SQLSTATE in the detail.
pub(crate) fn from_mysql(err: Error) -> DriverError {
    match err {
        Error::Server(server) => DriverError {
            code: Some(server.code.to_string()),
            detail: Some(format!("SQLSTATE {}", server.state)),
            ..DriverError::new(
                if server.code == QUERY_INTERRUPTED {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Server
                },
                server.message,
            )
        },
        // The client refused the statement itself: its values do not fit its placeholders
        // (`mysql_async` reads `:name` as one). That is no failure of the connection.
        Error::Driver(
            e @ (ClientError::StmtParamsMismatch { .. }
            | ClientError::StmtParamsNumberExceedsLimit { .. }
            | ClientError::Params(_)
            | ClientError::MixedParams),
        ) => DriverError::new(ErrorKind::Server, e.to_string()),
        other => DriverError::new(ErrorKind::Connection, other.to_string()),
    }
}

/// [`from_mysql`] for the refusal to take `sql`, with where a syntax error is in it.
pub(crate) fn from_statement(err: Error, sql: &str) -> DriverError {
    let syntax = matches!(&err, Error::Server(e) if SYNTAX_ERRORS.contains(&e.code));
    let mut error = from_mysql(err);
    if syntax {
        error.position = position(sql, &error.message);
    }
    error
}

/// A syntax error ends in `near '<statement from the failing token on>' at line N`.
fn position(sql: &str, message: &str) -> Option<u32> {
    let (_, rest) = message.split_once(" near '")?;
    let (mut quoted, number) = rest.rsplit_once("' at line ")?;
    if quoted.is_empty() {
        return character_position(sql, sql.len());
    }
    if quoted.len() >= QUOTED_BYTES {
        let kept = (0..=QUOTED_BYTES - CUT_BYTES).rev();
        quoted = &quoted[..kept.into_iter().find(|&i| quoted.is_char_boundary(i))?];
    }
    // The server drops leading space before it counts lines, and trailing `;`.
    let is_space = |c: char| c.is_ascii_whitespace() || c == '\x0b';
    let sent = sql.trim_start_matches(is_space);
    let (start, text) = line(sent, number.parse().ok()?)?;
    let mut found = text
        .char_indices()
        .map(|(i, _)| start + i)
        .filter(|&at| sent[at..].starts_with(quoted));
    // The quote runs to the end unless it was cut, which tells repeated tokens apart.
    let whole = |at: usize| sent[at..].trim_end_matches(|c| is_space(c) || c == ';') == quoted;
    let first = found.next()?;
    let at = std::iter::once(first).chain(found).find(|&at| whole(at));
    character_position(sql, sql.len() - sent.len() + at.unwrap_or(first))
}

/// [`from_mysql`] while opening a connection, where a refusal by the server (a wrong
/// password, an unknown database) means there is no connection.
pub(crate) fn from_connect(err: Error) -> DriverError {
    DriverError {
        kind: ErrorKind::Connection,
        ..from_mysql(err)
    }
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection is closed")
}

/// For a statement that was asked to stop and ended without the server saying so.
pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the statement was cancelled")
}

#[cfg(test)]
mod tests {
    use mysql_async::ServerError;

    use super::*;

    fn server(code: u16, state: &str) -> Error {
        Error::Server(ServerError {
            code,
            message: "message".to_owned(),
            state: state.to_owned(),
        })
    }

    fn near(quoted: &str, number: u32) -> String {
        format!("You have an error in your SQL syntax; near '{quoted}' at line {number}")
    }

    #[test]
    fn finds_the_quoted_rest_of_the_statement() {
        let cases = [
            ("select * fron t", "fron t", 1, 10),
            ("select 1\nfrom t\nwhere where", "where", 3, 23),
            ("select 'ñ' x y", "y", 1, 14),
            ("select 1\r\nfrom t\r\nx x", "x", 3, 21),
            ("\n\n  select * fron t;\n", "fron t", 1, 14),
            ("select a a from t", "a from t", 1, 10),
            ("select 'it''s' 'a'\nb", "'a'\nb", 1, 16),
        ];
        for (sql, quoted, number, expected) in cases {
            assert_eq!(
                position(sql, &near(quoted, number)),
                Some(expected),
                "{sql}"
            );
        }
    }

    #[test]
    fn a_statement_that_ended_early_fails_past_its_end() {
        assert_eq!(position("select * from\n", &near("", 1)), Some(15));
    }

    #[test]
    fn reads_a_quote_cut_inside_a_character() {
        let sql = format!("select 1 x y '{}'", "é".repeat(60));
        let quoted = format!("y '{}Ã", "é".repeat(38));
        assert_eq!(position(&sql, &near(&quoted, 1)), Some(12));
    }

    #[test]
    fn gives_no_position_it_cannot_tell() {
        for message in [
            "Table 'shop.t' doesn't exist".to_owned(),
            near("elsewhere", 1),
            near("t", 2),
            "near 't' at line one".to_owned(),
        ] {
            assert_eq!(position("select t", &message), None, "{message}");
        }
    }

    #[test]
    fn only_a_syntax_error_has_a_position() {
        let refused = |code| {
            Error::Server(ServerError {
                code,
                message: near("fron", 1),
                state: "42000".to_owned(),
            })
        };
        assert_eq!(from_statement(refused(1149), "fron").position, Some(1));
        assert_eq!(from_statement(refused(1146), "fron").position, None);
    }

    #[test]
    fn keeps_the_servers_code_message_and_state() {
        let err = from_mysql(server(1146, "42S02"));
        assert_eq!(err.kind, ErrorKind::Server);
        assert_eq!(err.code.as_deref(), Some("1146"));
        assert_eq!(err.message, "message");
        assert_eq!(err.detail.as_deref(), Some("SQLSTATE 42S02"));
    }

    #[test]
    fn an_interrupted_statement_is_cancelled() {
        assert_eq!(from_mysql(server(1317, "70100")).kind, ErrorKind::Cancelled);
    }

    #[test]
    fn a_statement_the_client_refuses_keeps_the_connection() {
        let refused = Error::Driver(ClientError::StmtParamsMismatch {
            required: 1,
            supplied: 0,
        });
        assert_eq!(from_mysql(refused).kind, ErrorKind::Server);
    }

    #[test]
    fn a_refused_connection_keeps_the_code() {
        let err = from_connect(server(1045, "28000"));
        assert_eq!(err.kind, ErrorKind::Connection);
        assert_eq!(err.code.as_deref(), Some("1045"));
    }
}
