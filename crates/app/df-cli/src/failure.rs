//! Why a query did not end well, as it is told on standard error.

use df_core::ai::AiError;
use df_core::query::line_and_column;
use df_driver_api::DriverError;
use df_sql::Statement;
use serde_json::json;

pub struct Failure {
    message: String,
    /// The server's own diagnostics.
    server: Option<Box<DriverError>>,
    /// The line and the column of the script, from 1.
    place: Option<(usize, usize)>,
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self {
            message: format!("{error:#}"),
            server: None,
            place: None,
        }
    }
}

impl Failure {
    /// `error` of `statement`: where the server says it is, or else where the statement
    /// starts.
    pub fn of_statement(script: &str, statement: &Statement<'_>, error: &AiError) -> Self {
        let server = error.driver_error().cloned();
        let within = server
            .as_ref()
            .and_then(|server| usize::try_from(server.position?).ok()?.checked_sub(1))
            .map_or(0, |characters| {
                let mut starts = statement.text.char_indices().map(|(at, _)| at);
                starts.nth(characters).unwrap_or(statement.text.len())
            });
        Self {
            message: error.to_string(),
            server: server.map(Box::new),
            place: Some(line_and_column(script, statement.span.start + within)),
        }
    }

    /// Says what would have let it run.
    pub fn because(mut self, reason: &str) -> Self {
        self.message = format!("{} ({reason})", self.message);
        self
    }

    pub fn text(&self, json: bool) -> String {
        let of_server = |get: fn(&DriverError) -> &Option<String>| {
            let server = self.server.as_ref();
            server.and_then(|server| get(server).as_deref())
        };
        let detail = of_server(|server| &server.detail);
        let hint = of_server(|server| &server.hint);
        if json {
            let error = json!({
                "message": self.message,
                "code": of_server(|server| &server.code),
                "detail": detail,
                "hint": hint,
                "line": self.place.map(|(line, _)| line),
                "column": self.place.map(|(_, column)| column),
            });
            return json!({ "error": error }).to_string();
        }
        let place = self.place.map_or_else(String::new, |(line, column)| {
            format!("line {line}, column {column}: ")
        });
        let mut text = format!("error: {place}{}", self.message);
        for (name, more) in [("detail", detail), ("hint", hint)] {
            if let Some(more) = more {
                text.push_str(&format!("\n{name}: {more}"));
            }
        }
        text
    }
}
