//! A statement as the database command it stands for. All that is refused is refused here,
//! before anything is sent.

mod arguments;
mod collection;
mod find;
mod schema;
#[cfg(test)]
mod tests;
mod write;

use df_driver_api::{DriverError, ErrorKind, character_position};
use df_sql::mongo::{Call, Operation};
use mongodb::bson::{Bson, Document};

use crate::catalog;

#[derive(Debug, PartialEq)]
pub(crate) struct Statement {
    /// `None` for the session's own.
    pub database: Option<String>,
    pub command: Document,
    pub reply: Reply,
}

/// What the reply to a command holds.
#[derive(Debug, PartialEq)]
pub(crate) enum Reply {
    /// A cursor whose documents are rows.
    Documents,
    /// A cursor of collections, shown by name.
    Names,
    /// The values of one field.
    Values {
        field: String,
    },
    Count,
    /// How many documents a write found.
    Changed,
    /// Nothing to show: a collection or an index was made or dropped.
    Done,
}

/// Why a call is not sent, and the byte of the statement it is about.
#[derive(Debug, PartialEq)]
struct Refusal {
    message: String,
    at: usize,
}

impl Refusal {
    fn new(call: &Call, message: String) -> Self {
        let at = call.at;
        Self { message, at }
    }

    fn unknown(call: &Call, place: &str) -> Self {
        Self::new(call, format!("`{}` is not supported {place}", call.name))
    }
}

impl Statement {
    pub(crate) fn parse(sql: &str, max_rows: usize, read_only: bool) -> Result<Self, DriverError> {
        let refused = |kind, message: String, at| DriverError {
            position: character_position(sql, at),
            ..DriverError::new(kind, message)
        };
        let operation = Operation::parse(sql)
            .map_err(|err| refused(ErrorKind::Unsupported, err.message, err.at))?;
        let (command, reply) = plan(&operation, max_rows)
            .map_err(|refusal| refused(ErrorKind::Unsupported, refusal.message, refusal.at))?;
        if read_only && let Some(write) = written_by(&operation, &command, &reply) {
            let message = format!("the session is read-only: `{write}` was not sent");
            let at = operation.calls.first().map_or(0, |call| call.at);
            return Err(refused(ErrorKind::Server, message, at));
        }
        Ok(Self {
            database: operation.database,
            command,
            reply,
        })
    }
}

fn plan(operation: &Operation, max_rows: usize) -> Result<(Document, Reply), Refusal> {
    // `Operation` promises a call; without one there is nothing to refuse at.
    let Some((call, rest)) = operation.calls.split_first() else {
        let message = "expected a method".to_owned();
        return Err(Refusal { message, at: 0 });
    };
    match &operation.collection {
        Some(name) => collection::plan(name, call, rest, max_rows),
        None if call.name == "getCollectionNames" => {
            arguments::none(call)?;
            arguments::last(call, rest)?;
            Ok((catalog::list_command(), Reply::Names))
        }
        None if call.name == "createCollection" => {
            arguments::last(call, rest)?;
            schema::create_collection(call)
        }
        None => Err(Refusal::unknown(call, "on a database")),
    }
}

/// The method or the stage of an aggregate that writes, if any does.
fn written_by<'c>(
    operation: &'c Operation,
    command: &'c Document,
    reply: &Reply,
) -> Option<&'c str> {
    if matches!(reply, Reply::Changed | Reply::Done) {
        return operation.calls.first().map(|call| call.name.as_str());
    }
    let stages = command.get_array("pipeline").ok()?;
    let mut names = stages
        .iter()
        .filter_map(Bson::as_document)
        .flat_map(Document::keys);
    // The server takes them only as a stage of the aggregate itself.
    names
        .find(|name| matches!(name.as_str(), "$out" | "$merge"))
        .map(String::as_str)
}
