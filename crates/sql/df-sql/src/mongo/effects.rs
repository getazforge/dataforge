//! What running an expression may change, and what it takes from a whole collection: every
//! document, or one of no one's choosing, changed or deleted for want of a filter, or the
//! collection dropped.

use super::{Call, Operation, Value};
use crate::loss::{Effect, Loss};

/// The methods that only read.
const READS: [&str; 8] = [
    "aggregate",
    "count",
    "countDocuments",
    "distinct",
    "estimatedDocumentCount",
    "find",
    "findOne",
    "getCollectionNames",
];

/// Whether running `text` may change something. What cannot be told to only read counts as
/// a write.
pub fn may_write(text: &str) -> bool {
    let Ok(operation) = Operation::parse(text) else {
        return true;
    };
    operation
        .calls
        .first()
        .is_none_or(|call| match &*call.name {
            "getIndexes" => false,
            "aggregate" => call.args.iter().any(writes_out),
            name => !READS.contains(&name),
        })
}

/// Whether a stage of an aggregate, or an array of them, puts its documents somewhere.
fn writes_out(stage: &Value) -> bool {
    match stage {
        Value::Array(stages) => stages.iter().any(writes_out),
        Value::Object(fields) => fields
            .iter()
            .any(|(name, _)| name == "$out" || name == "$merge"),
        _ => false,
    }
}

/// What running `text` takes away; nothing for one that cannot be read, and so not run.
pub fn losses(text: &str) -> Vec<Loss> {
    let Ok(operation) = Operation::parse(text) else {
        return Vec::new();
    };
    let Some(effect) = operation.calls.first().and_then(effect) else {
        return Vec::new();
    };
    let Some(collection) = operation.collection else {
        return Vec::new();
    };
    let path = operation.database.into_iter().chain([collection]).collect();
    vec![Loss::of_documents(effect, path)]
}

fn effect(call: &Call) -> Option<Effect> {
    let unfiltered = matches!(call.args.first(), Some(Value::Object(filter)) if filter.is_empty());
    match &*call.name {
        "updateMany" if unfiltered => Some(Effect::UpdateAll),
        "updateOne" | "replaceOne" if unfiltered => Some(Effect::UpdateSome),
        "deleteMany" if unfiltered => Some(Effect::DeleteAll),
        "deleteOne" if unfiltered => Some(Effect::DeleteSome),
        "drop" => Some(Effect::DropTable),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lost(text: &str) -> Vec<String> {
        losses(text).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_write_without_a_filter_is_a_loss() {
        let cases = [
            ("db.c.deleteMany({})", "Delete every document of c"),
            ("db.c.deleteOne({});", "Delete arbitrary documents of c"),
            (
                "db.c.updateMany({}, {$set: {a: 1}})",
                "Update every document of c",
            ),
            (
                "db.c.updateOne({ }, {$set: {a: 1}})",
                "Update arbitrary documents of c",
            ),
            (
                "db.c.replaceOne({}, {a: 1})",
                "Update arbitrary documents of c",
            ),
            ("db.getSiblingDB('d').a.b.drop()", "Drop collection d.a.b"),
        ];
        for (text, expected) in cases {
            assert_eq!(lost(text), [expected], "{text}");
        }
        for text in [
            "db.c.deleteMany({a: 1})",
            "db.c.updateMany({a: null}, {$set: {a: 1}})",
            "db.c.find({})",
            "db.c.deleteMany(",
        ] {
            assert!(lost(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn only_what_surely_reads_is_not_a_write() {
        for text in [
            "db.c.find().sort({a: 1})",
            "db.c.aggregate([{$match: {a: '$out'}}])",
            "db.getCollectionNames()",
            "db.c.getIndexes()",
        ] {
            assert!(!may_write(text), "{text}");
        }
        for text in [
            "db.c.insertOne({})",
            "db.c.drop()",
            "db.c.aggregate([{$out: 'd'}])",
            "db.c.aggregate({$match: {}}, {$merge: {into: 'd'}})",
            "db.c.mapReduce()",
            "show dbs",
        ] {
            assert!(may_write(text), "{text}");
        }
    }
}
