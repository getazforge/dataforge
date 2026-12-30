//! The calls that write documents.

use df_sql::mongo::{Call, Value};
use mongodb::bson::{Bson, Document, doc};

use super::{Refusal, Reply, arguments};

/// What a write of one or of many documents may be told beside its filter.
const UPDATE_OPTIONS: [&str; 4] = ["upsert", "arrayFilters", "collation", "hint"];

pub(super) fn insert_one(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let document = arguments::one_document(call, "a document")?;
    Ok(insert(collection, vec![document.into()]))
}

pub(super) fn insert_many(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "an array of documents";
    let [Value::Array(documents)] = call.args.as_slice() else {
        return Err(arguments::wrong(call, takes));
    };
    if documents.is_empty() || !documents.iter().all(is_object) {
        return Err(arguments::wrong(call, takes));
    }
    let documents = documents.iter().map(|one| arguments::bson(call, one));
    Ok(insert(collection, documents.collect::<Result<_, _>>()?))
}

fn insert(collection: &str, documents: Vec<Bson>) -> (Document, Reply) {
    let command = doc! {"insert": collection, "documents": documents};
    (command, Reply::Changed)
}

/// `updateOne`, or `updateMany` when `multi`. The server would take a document without
/// operators as the whole new document, so, as the shell does, one is refused.
pub(super) fn update(
    collection: &str,
    call: &Call,
    multi: bool,
) -> Result<(Document, Reply), Refusal> {
    let takes = "a filter, a document of operators, such as `$set`, and options";
    let [filter @ Value::Object(_), update, options @ ..] = call.args.as_slice() else {
        return Err(arguments::wrong(call, takes));
    };
    let updates = match update {
        Value::Object(fields) => {
            !fields.is_empty() && fields.iter().all(|(name, _)| name.starts_with('$'))
        }
        // An aggregation pipeline.
        Value::Array(stages) => stages.iter().all(is_object),
        _ => false,
    };
    if !updates {
        return Err(arguments::wrong(call, takes));
    }
    change(collection, call, filter, update, options, multi)
}

pub(super) fn replace_one(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "a filter, a document without operators and options";
    let [
        filter @ Value::Object(_),
        document @ Value::Object(fields),
        options @ ..,
    ] = call.args.as_slice()
    else {
        return Err(arguments::wrong(call, takes));
    };
    if fields.iter().any(|(name, _)| name.starts_with('$')) {
        return Err(arguments::wrong(call, takes));
    }
    change(collection, call, filter, document, options, false)
}

fn change(
    collection: &str,
    call: &Call,
    filter: &Value,
    with: &Value,
    options: &[Value],
    multi: bool,
) -> Result<(Document, Reply), Refusal> {
    let mut update = doc! {
        "q": arguments::bson(call, filter)?,
        "u": arguments::bson(call, with)?,
    };
    if multi {
        update.insert("multi", true);
    }
    update.extend(arguments::options(call, options, &UPDATE_OPTIONS)?);
    let command = doc! {"update": collection, "updates": [update]};
    Ok((command, Reply::Changed))
}

/// `deleteOne`, or `deleteMany` when `multi`.
pub(super) fn delete(
    collection: &str,
    call: &Call,
    multi: bool,
) -> Result<(Document, Reply), Refusal> {
    let filter = arguments::one_document(call, "a filter")?;
    // The server's way of saying all of them is a limit of none.
    let delete = doc! {"q": filter, "limit": i32::from(!multi)};
    let command = doc! {"delete": collection, "deletes": [delete]};
    Ok((command, Reply::Changed))
}

fn is_object(value: &Value) -> bool {
    matches!(value, Value::Object(_))
}
