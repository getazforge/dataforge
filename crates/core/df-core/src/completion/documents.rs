//! What the editor offers in a MongoDB expression: collections after `db.`, the methods
//! the driver runs after a collection, and the fields of its documents where one is named.

use df_sql::mongo::{self, Place, Site};

use super::{Suggestion, SuggestionKind};
use crate::{CoreError, Explorer};

const DATABASE_METHODS: [&str; 4] = [
    "createCollection",
    "getCollection",
    "getCollectionNames",
    "getSiblingDB",
];

const COLLECTION_METHODS: [&str; 18] = [
    "aggregate",
    "countDocuments",
    "createIndex",
    "deleteMany",
    "deleteOne",
    "distinct",
    "drop",
    "dropIndex",
    "dropIndexes",
    "estimatedDocumentCount",
    "find",
    "findOne",
    "getIndexes",
    "insertMany",
    "insertOne",
    "replaceOne",
    "updateMany",
    "updateOne",
];

/// The suggestions for a word that starts at byte `word` of `text`, on a session whose own
/// database is `home`. Collections and fields come from the explorer's cache; a field is
/// one of those a sample of the collection has.
pub async fn complete_documents(
    text: &str,
    word: usize,
    home: &str,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let Some(Site { place, database }) = mongo::site(text, word) else {
        return Ok(Vec::new());
    };
    let database = database.as_deref().unwrap_or(home);
    Ok(match place {
        Place::Database => {
            let names = collections(explorer, database).await?;
            let names = names.into_iter().map(|name| {
                let insert = match is_identifier(&name) {
                    true => name.clone(),
                    false => format!("getCollection({})", mongo::quoted(&name)),
                };
                collection(name, insert)
            });
            names.chain(methods(&DATABASE_METHODS)).collect()
        }
        Place::CollectionName => {
            let names = collections(explorer, database).await?;
            names
                .into_iter()
                .map(|name| collection(name.clone(), name))
                .collect()
        }
        Place::Collection(start) => {
            // The name of a collection can go on after a point.
            let names = collections(explorer, database).await?;
            let start = format!("{start}.");
            let rest = names.iter().filter_map(|name| name.strip_prefix(&start));
            rest.map(|rest| collection(rest.to_owned(), rest.to_owned()))
                .chain(methods(&COLLECTION_METHODS))
                .collect()
        }
        Place::Chain(method) => {
            let after: &[&str] = match method.as_str() {
                "find" => &[
                    "sort", "project", "skip", "limit", "count", "toArray", "pretty",
                ],
                "aggregate" => &["toArray", "pretty"],
                _ => &[],
            };
            methods(after).collect()
        }
        Place::Field {
            collection: name,
            quoted,
        } => {
            // One that is not there has no fields, and must not be remembered as such.
            if !collections(explorer, database).await?.contains(&name) {
                return Ok(Vec::new());
            }
            let details = explorer.table(database, &name).await?;
            let field = |column: &df_driver_api::ColumnInfo| Suggestion {
                name: column.name.clone(),
                kind: SuggestionKind::Column {
                    type_name: column.type_name.clone(),
                },
                insert: match quoted || is_identifier(&column.name) {
                    true => column.name.clone(),
                    false => mongo::quoted(&column.name),
                },
            };
            details.columns.iter().map(field).collect()
        }
    })
}

/// Collections and views, by name.
async fn collections(explorer: &mut Explorer, database: &str) -> Result<Vec<String>, CoreError> {
    let objects = explorer.schema(database).await?;
    let tables = objects.tables.iter().map(|table| table.name.clone());
    Ok(tables.chain(objects.views.iter().cloned()).collect())
}

/// Whether the shell reads `name` without quotes.
fn is_identifier(name: &str) -> bool {
    let starts = |c: char| c.is_alphabetic() || c == '_' || c == '$';
    name.starts_with(starts) && name.chars().all(|c| starts(c) || c.is_numeric())
}

fn collection(name: String, insert: String) -> Suggestion {
    Suggestion {
        name,
        kind: SuggestionKind::Collection,
        insert,
    }
}

fn methods<'a>(names: &'a [&str]) -> impl Iterator<Item = Suggestion> + 'a {
    names.iter().map(|name| Suggestion {
        name: (*name).to_owned(),
        kind: SuggestionKind::Method,
        insert: (*name).to_owned(),
    })
}
