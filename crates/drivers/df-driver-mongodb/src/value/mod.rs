//! What the server sends, as df-sql's values, and those values as BSON.

mod date;
mod read;
mod write;

use df_driver_api::DriverError;
use df_sql::mongo::Value;
use mongodb::bson::{Document, RawBsonRef, RawDocument, RawDocumentBuf};

use crate::error;

pub(crate) use read::fields;
pub(crate) use write::{document, write};

/// A document: its fields in order, one of them twice if it was stored so.
pub(crate) type Fields = Vec<(String, Value)>;

/// A command as it is typed in the shell.
pub(crate) fn command_text(database: &str, command: &Document) -> String {
    // The driver's own commands are plain, so the conversion does not fail.
    let command = RawDocumentBuf::try_from(command)
        .ok()
        .and_then(|command| fields(&command).ok())
        .unwrap_or_default();
    let command = Value::Object(command).shell();
    if database == "admin" {
        return format!("db.adminCommand({command})");
    }
    let database = Value::String(database.to_owned()).shell();
    format!("db.getSiblingDB({database}).runCommand({command})")
}

/// The values in the reply to `distinct`.
pub(crate) fn distinct(reply: &RawDocument) -> Result<Vec<Value>, DriverError> {
    let values = reply
        .get_array("values")
        .map_err(|_| error::unexpected("distinct"))?;
    read::items(values).map_err(|err| error::from_bson(&err))
}

/// The `n` of a reply, or of the one document an aggregate that counts gives; it gives none
/// when there is nothing to count.
pub(crate) fn count(reply: &RawDocument) -> Result<i64, DriverError> {
    let number = |document: &RawDocument| match document.get("n") {
        Ok(Some(RawBsonRef::Int32(n))) => Some(i64::from(n)),
        Ok(Some(RawBsonRef::Int64(n))) => Some(n),
        // How a sharded cluster adds up its parts; a count is exact as a double.
        Ok(Some(RawBsonRef::Double(n))) => Some(n as i64),
        _ => None,
    };
    let Ok(cursor) = reply.get_document("cursor") else {
        return number(reply).ok_or_else(|| error::unexpected("the count"));
    };
    let first = cursor.get_array("firstBatch").and_then(|batch| {
        let empty = batch.is_empty();
        (!empty).then(|| batch.get_document(0)).transpose()
    });
    match first {
        Ok(None) => Ok(0),
        Ok(Some(document)) => number(document).ok_or_else(|| error::unexpected("the count")),
        Err(_) => Err(error::unexpected("the count")),
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{doc, rawdoc};

    use super::*;

    #[test]
    fn the_drivers_commands_read_like_the_shells() {
        assert_eq!(
            command_text("admin", &doc! {"listDatabases": 1, "nameOnly": true}),
            "db.adminCommand({listDatabases: 1, nameOnly: true})"
        );
        assert_eq!(
            command_text(
                "my \"db\"",
                &doc! {"listCollections": 1, "filter": {"a.b": "c"}}
            ),
            r#"db.getSiblingDB("my \"db\"").runCommand({listCollections: 1, filter: {"a.b": "c"}})"#
        );
    }

    #[test]
    fn counts_are_read_from_either_reply() {
        assert_eq!(count(&rawdoc! {"n": 3, "ok": 1.0}), Ok(3));
        assert_eq!(count(&rawdoc! {"n": 3.0}), Ok(3));
        let counted = rawdoc! {"cursor": {"firstBatch": [{"_id": 1, "n": 5_i64}], "id": 0_i64}};
        assert_eq!(count(&counted), Ok(5));
        assert_eq!(count(&rawdoc! {"cursor": {"firstBatch": []}}), Ok(0));
        assert!(count(&rawdoc! {"ok": 1.0}).is_err());
    }
}
