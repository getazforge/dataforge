//! What the explorer shows: databases, their collections and views, and what a sample of a
//! collection says about its fields.

use df_driver_api::{
    ColumnInfo, DriverError, IndexInfo, KeyInfo, SchemaObjects, ServerInfo, TableDetails,
    TableEntry,
};
use df_sql::mongo::{Value, common_type};
use mongodb::bson::{Document, doc};

use crate::value::Fields;
use crate::{MongoSession, error, rows};

/// The databases of the server itself.
const SYSTEM: [&str; 3] = ["admin", "config", "local"];

/// How many documents tell the fields of a collection.
const SAMPLE: usize = 100;

/// The server's `NamespaceNotFound`.
const NOT_FOUND: &str = "26";

pub(crate) async fn databases(session: &mut MongoSession) -> Result<Vec<String>, DriverError> {
    let mut names = all_databases(session).await?;
    names.push(session.home.clone());
    names.retain(|name| !SYSTEM.contains(&name.as_str()));
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

pub(crate) async fn system_databases(
    session: &mut MongoSession,
) -> Result<Vec<String>, DriverError> {
    let mut names = all_databases(session).await?;
    names.retain(|name| SYSTEM.contains(&name.as_str()));
    names.sort_unstable();
    Ok(names)
}

async fn all_databases(session: &mut MongoSession) -> Result<Vec<String>, DriverError> {
    let command = doc! {"listDatabases": 1, "nameOnly": true};
    let reply = session.command("admin", command).await?;
    let unexpected = || error::unexpected("listDatabases");
    let reply = Document::try_from(reply).map_err(|_| unexpected())?;
    let databases = reply.get_array("databases").map_err(|_| unexpected())?;
    databases
        .iter()
        .map(|database| {
            let name = database.as_document()?.get_str("name").ok()?;
            Some(name.to_owned())
        })
        .collect::<Option<_>>()
        .ok_or_else(unexpected)
}

/// Lists collections and views. The names alone, and only those the user may read, are what
/// a user without the right to list a database can still ask for.
pub(crate) fn list_command() -> Document {
    doc! {"listCollections": 1, "nameOnly": true, "authorizedCollections": true}
}

/// The names of a list of collections, sorted.
pub(crate) fn names(entries: Vec<Fields>) -> Vec<String> {
    let mut names: Vec<_> = entries
        .iter()
        .filter_map(|entry| text(entry, "name"))
        .map(str::to_owned)
        .collect();
    names.sort_unstable();
    names
}

pub(crate) async fn collections(
    session: &mut MongoSession,
    database: &str,
) -> Result<SchemaObjects, DriverError> {
    let mut entries = session
        .documents(database, list_command(), usize::MAX)
        .await?;
    entries.retain(|entry| !text(entry, "name").is_some_and(|name| name.starts_with("system.")));
    let (views, tables) = entries.into_iter().partition(is_view);
    let table = |name| TableEntry {
        name,
        ..TableEntry::default()
    };
    Ok(SchemaObjects {
        tables: names(tables).into_iter().map(table).collect(),
        views: names(views),
        ..SchemaObjects::default()
    })
}

pub(crate) async fn describe(
    session: &mut MongoSession,
    database: &str,
    name: &str,
) -> Result<TableDetails, DriverError> {
    let mut command = list_command();
    command.insert("filter", doc! {"name": name});
    let found = session.documents(database, command, 1).await?;
    let Some(entry) = found.first() else {
        return Ok(TableDetails::default());
    };
    let sample = doc! {"find": name, "limit": SAMPLE as i64};
    let sample = session.documents(database, sample, SAMPLE).await?;
    let indexes = match is_view(entry) {
        true => Vec::new(),
        false => indexes(session, database, name).await?,
    };
    Ok(TableDetails {
        columns: columns(&sample),
        keys: vec![KeyInfo {
            name: "_id_".to_owned(),
            columns: vec!["_id".to_owned()],
            primary: true,
        }],
        indexes,
        ..TableDetails::default()
    })
}

/// The fields of the sample, always with the `_id` that every stored document has.
fn columns(sample: &[Fields]) -> Vec<ColumnInfo> {
    let mut columns: Vec<_> = rows::columns(sample)
        .into_iter()
        .map(|column| (column.name, column.type_name))
        .collect();
    if columns.first().is_none_or(|(name, _)| name != "_id") {
        columns.insert(0, ("_id".to_owned(), common_type([]).to_owned()));
    }
    columns
        .into_iter()
        .map(|(name, type_name)| ColumnInfo {
            nullable: name != "_id",
            name,
            type_name,
            enum_labels: Vec::new(),
        })
        .collect()
}

async fn indexes(
    session: &mut MongoSession,
    database: &str,
    collection: &str,
) -> Result<Vec<IndexInfo>, DriverError> {
    let command = doc! {"listIndexes": collection};
    let entries = match session.documents(database, command, usize::MAX).await {
        Ok(entries) => entries,
        // Dropped since it was listed.
        Err(err) if err.code.as_deref() == Some(NOT_FOUND) => Vec::new(),
        Err(err) => return Err(err),
    };
    let index = |entry: &Fields| {
        let name = text(entry, "name")?;
        Some(IndexInfo {
            name: name.to_owned(),
            // The server does not say it of the index on `_id`.
            unique: name == "_id_" || field(entry, "unique") == Some(&Value::Bool(true)),
        })
    };
    Ok(entries.iter().filter_map(index).collect())
}

pub(crate) async fn server_info(session: &mut MongoSession) -> Result<ServerInfo, DriverError> {
    let reply = session.command("admin", doc! {"buildInfo": 1}).await?;
    let version = reply
        .get_str("version")
        .map_err(|_| error::unexpected("buildInfo"))?;
    Ok(ServerInfo {
        product: "MongoDB".to_owned(),
        version: version.to_owned(),
    })
}

fn is_view(entry: &Fields) -> bool {
    text(entry, "type") == Some("view")
}

fn text<'f>(fields: &'f Fields, name: &str) -> Option<&'f str> {
    match field(fields, name)? {
        Value::String(text) => Some(text),
        _ => None,
    }
}

fn field<'f>(fields: &'f Fields, name: &str) -> Option<&'f Value> {
    let (_, value) = fields.iter().find(|(known, _)| known == name)?;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_always_has_the_id_and_only_it_is_required() {
        let described = |sample: &[Fields]| -> Vec<_> {
            let column = |c: ColumnInfo| (c.name, c.type_name, c.nullable);
            columns(sample).into_iter().map(column).collect()
        };
        let is = |name: &str, kind: &str, null| (name.to_owned(), kind.to_owned(), null);
        assert_eq!(described(&[]), [is("_id", common_type([]), false)]);
        let sample = [vec![
            ("a".to_owned(), Value::Int(1)),
            ("_id".to_owned(), Value::ObjectId("0".repeat(24))),
        ]];
        let expected = [is("_id", "objectId", false), is("a", "int", true)];
        assert_eq!(described(&sample), expected);
    }
}
