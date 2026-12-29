//! The calls that make and drop collections and indexes.

use df_sql::mongo::{Call, Value};
use mongodb::bson::{Bson, Document, doc};

use super::{Refusal, Reply, arguments};

pub(super) fn create_index(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "a document of fields and directions, and options";
    let [keys @ Value::Object(fields), options @ ..] = call.args.as_slice() else {
        return Err(arguments::wrong(call, takes));
    };
    if fields.is_empty() {
        return Err(arguments::wrong(call, takes));
    }
    let Bson::Document(keys) = arguments::bson(call, keys)? else {
        return Err(arguments::wrong(call, takes));
    };
    let mut index = doc! {"name": index_name(&keys), "key": keys};
    let options = match options {
        [] => Document::new(),
        [options @ Value::Object(_)] => match arguments::bson(call, options)? {
            Bson::Document(options) => options,
            _ => return Err(arguments::wrong(call, takes)),
        },
        _ => return Err(arguments::wrong(call, takes)),
    };
    // The server refuses what it does not know, and `key` is the first argument's.
    if options.contains_key("key") {
        return Err(arguments::wrong(call, takes));
    }
    index.extend(options);
    let command = doc! {"createIndexes": collection, "indexes": [index]};
    Ok((command, Reply::Done))
}

/// The name the shell gives an index: each field and its direction.
fn index_name(keys: &Document) -> String {
    let part = |(field, direction): (&String, &Bson)| match direction {
        Bson::String(kind) => format!("{field}_{kind}"),
        direction => format!("{field}_{direction}"),
    };
    keys.iter().map(part).collect::<Vec<_>>().join("_")
}

/// `dropIndex` takes one index, by its name or its fields; only `dropIndexes` takes all.
pub(super) fn drop_index(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "the name or the fields of one index";
    let index = match call.args.as_slice() {
        [Value::String(name)] if name != "*" => Bson::from(name.as_str()),
        [keys @ Value::Object(_)] => arguments::bson(call, keys)?,
        _ => return Err(arguments::wrong(call, takes)),
    };
    Ok(drop_indexes_of(collection, index))
}

pub(super) fn drop_indexes(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "nothing, or the names of indexes";
    let index = match call.args.as_slice() {
        [] => Bson::from("*"),
        [name @ Value::String(_)] => arguments::bson(call, name)?,
        [names @ Value::Array(items)] if items.iter().all(|i| matches!(i, Value::String(_))) => {
            arguments::bson(call, names)?
        }
        _ => return Err(arguments::wrong(call, takes)),
    };
    Ok(drop_indexes_of(collection, index))
}

fn drop_indexes_of(collection: &str, index: Bson) -> (Document, Reply) {
    let command = doc! {"dropIndexes": collection, "index": index};
    (command, Reply::Done)
}

pub(super) fn create_collection(call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "a name and options";
    let [Value::String(name), options @ ..] = call.args.as_slice() else {
        return Err(arguments::wrong(call, takes));
    };
    const OPTIONS: [&str; 7] = [
        "capped",
        "size",
        "max",
        "validator",
        "validationLevel",
        "validationAction",
        "collation",
    ];
    let mut command = doc! {"create": name};
    command.extend(arguments::options(call, options, &OPTIONS)?);
    Ok((command, Reply::Done))
}
