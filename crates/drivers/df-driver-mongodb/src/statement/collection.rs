use df_sql::mongo::{Call, Value};
use mongodb::bson::{Bson, Document, doc};

use super::{Refusal, Reply, arguments, find};

/// The command and the reply of `call` on the collection `name`, with the calls after it.
pub(super) fn plan(
    name: &str,
    call: &Call,
    rest: &[Call],
    max_rows: usize,
) -> Result<(Document, Reply), Refusal> {
    match call.name.as_str() {
        "find" => return find::find(name, call, rest, max_rows),
        "aggregate" => return aggregate(name, call, rest, max_rows),
        _ => {}
    }
    let planned = match call.name.as_str() {
        "findOne" => find::find_one(name, call)?,
        "countDocuments" => count_documents(name, call)?,
        "estimatedDocumentCount" => {
            arguments::none(call)?;
            (doc! {"count": name}, Reply::Count)
        }
        "distinct" => distinct(name, call)?,
        "insertOne" => {
            let document = arguments::one_document(call, "a document")?;
            (
                doc! {"insert": name, "documents": [document]},
                Reply::Changed,
            )
        }
        "updateOne" => update_one(name, call)?,
        "deleteOne" => {
            let filter = arguments::one_document(call, "a filter")?;
            let delete = doc! {"q": filter, "limit": 1};
            (doc! {"delete": name, "deletes": [delete]}, Reply::Changed)
        }
        _ => return Err(Refusal::unknown(call, "on a collection")),
    };
    arguments::last(call, rest)?;
    Ok(planned)
}

/// The stages come as one array or as an argument each.
fn aggregate(
    name: &str,
    call: &Call,
    rest: &[Call],
    max_rows: usize,
) -> Result<(Document, Reply), Refusal> {
    let stages = match call.args.as_slice() {
        [Value::Array(stages)] => stages,
        stages => stages,
    };
    if !stages.iter().all(|stage| matches!(stage, Value::Object(_))) {
        return Err(arguments::wrong(call, "an array of stages"));
    }
    let stages = stages.iter().map(|stage| arguments::bson(call, stage));
    let stages: Vec<Bson> = stages.collect::<Result<_, _>>()?;
    for call in rest {
        match call.name.as_str() {
            "toArray" | "pretty" => arguments::none(call)?,
            _ => return Err(Refusal::unknown(call, "after `aggregate`")),
        }
    }
    let batch = find::wanted(max_rows).min(i32::MAX.into());
    let command = doc! {"aggregate": name, "pipeline": stages, "cursor": {"batchSize": batch}};
    Ok((command, Reply::Documents))
}

/// Counts the documents themselves, as the shell does: the `count` command may be off on a
/// sharded cluster.
fn count_documents(name: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let filter = arguments::documents(call, 0..=1, "a filter")?.pop();
    let pipeline = vec![
        doc! {"$match": filter.unwrap_or_default()},
        doc! {"$group": {"_id": 1, "n": {"$sum": 1}}},
    ];
    let command = doc! {"aggregate": name, "pipeline": pipeline, "cursor": {}};
    Ok((command, Reply::Count))
}

fn distinct(name: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let (field, filter) = match call.args.as_slice() {
        [Value::String(field)] => (field, Bson::Document(Document::new())),
        [Value::String(field), filter @ Value::Object(_)] => {
            (field, arguments::bson(call, filter)?)
        }
        _ => return Err(arguments::wrong(call, "a field name and a filter")),
    };
    let command = doc! {"distinct": name, "key": field, "query": filter};
    let field = field.clone();
    Ok((command, Reply::Values { field }))
}

/// The server would take a document without operators as the whole new document, so, as the
/// shell does, one is refused.
fn update_one(name: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let takes = "a filter and a document of operators, such as `$set`";
    let [filter @ Value::Object(_), update] = call.args.as_slice() else {
        return Err(arguments::wrong(call, takes));
    };
    let updates = match update {
        Value::Object(fields) => {
            !fields.is_empty() && fields.iter().all(|(name, _)| name.starts_with('$'))
        }
        // An aggregation pipeline.
        Value::Array(stages) => stages.iter().all(|stage| matches!(stage, Value::Object(_))),
        _ => false,
    };
    if !updates {
        return Err(arguments::wrong(call, takes));
    }
    let update = doc! {"q": arguments::bson(call, filter)?, "u": arguments::bson(call, update)?};
    let command = doc! {"update": name, "updates": [update]};
    Ok((command, Reply::Changed))
}
