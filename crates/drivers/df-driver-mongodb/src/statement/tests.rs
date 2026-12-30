use mongodb::bson::{DateTime, doc};

use super::*;

fn parse(sql: &str) -> Statement {
    Statement::parse(sql, 10, false).unwrap_or_else(|err| panic!("{sql}: {err}"))
}

fn command(sql: &str) -> Document {
    parse(sql).command
}

fn refused(sql: &str) -> (String, Option<u32>) {
    let err = Statement::parse(sql, 10, false).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Unsupported, "{sql}");
    (err.message, err.position)
}

#[test]
fn a_find_is_one_command() {
    let sql = "db.getSiblingDB(\"shop\").getCollection(\"c\").find({a: {$gt: 1}}, {b: 1})\
               .sort({_id: 1}).skip(3).limit(-5).toArray()";
    let statement = parse(sql);
    assert_eq!(statement.database.as_deref(), Some("shop"));
    assert_eq!(statement.reply, Reply::Documents);
    let expected = doc! {
        "find": "c", "filter": {"a": {"$gt": 1}}, "projection": {"b": 1},
        "sort": {"_id": 1}, "skip": 3_i64, "limit": 5_i64,
    };
    assert_eq!(statement.command, expected);
}

#[test]
fn no_more_is_asked_for_than_is_shown() {
    let limit = |sql: &str| command(sql).get_i64("limit").unwrap();
    assert_eq!(limit("db.c.find()"), 11);
    assert_eq!(limit("db.c.find().limit(0)"), 11);
    assert_eq!(limit("db.c.find().limit(500)"), 11);
    assert_eq!(limit("db.c.find().limit(11)"), 11);
    assert_eq!(limit("db.c.find().limit(2)"), 2);
    assert_eq!(limit("db.c.findOne({})"), 1);
    let all = Statement::parse("db.c.find()", usize::MAX, false).unwrap();
    assert_eq!(all.command.get_i64("limit").unwrap(), i64::MAX);
}

#[test]
fn an_aggregate_takes_its_stages_either_way() {
    let expected = doc! {
        "aggregate": "c", "pipeline": [{"$match": {}}, {"$count": "n"}],
        "cursor": {"batchSize": 11_i64},
    };
    let array = "db.c.aggregate([{$match: {}}, {$count: 'n'}]).toArray()";
    assert_eq!(command(array), expected);
    assert_eq!(
        command("db.c.aggregate({$match: {}}, {$count: 'n'})"),
        expected
    );
}

#[test]
fn counts_and_values_have_their_commands() {
    let counted = parse("db.c.find({a: 1}).limit(2).count()");
    let expected = doc! {"count": "c", "query": {"a": 1}};
    assert_eq!((counted.command, counted.reply), (expected, Reply::Count));
    let estimated = command("db.c.estimatedDocumentCount()");
    assert_eq!(estimated, doc! {"count": "c"});
    let exact = command("db.c.countDocuments({a: 1})");
    let matched = exact.get_array("pipeline").unwrap()[0].clone();
    assert_eq!(matched, Bson::from(doc! {"$match": {"a": 1}}));
    let distinct = parse("db.c.distinct('a.b', {x: 1})");
    let expected = doc! {"distinct": "c", "key": "a.b", "query": {"x": 1}};
    assert_eq!(distinct.command, expected);
    let field = "a.b".to_owned();
    assert_eq!(distinct.reply, Reply::Values { field });
    assert_eq!(parse("db.getCollectionNames()").reply, Reply::Names);
}

#[test]
fn writes_are_for_one_document() {
    let date = DateTime::from_millis(0);
    assert_eq!(
        command("db.c.insertOne({at: ISODate('1970-01-01')})"),
        doc! {"insert": "c", "documents": [{"at": date}]}
    );
    let update = parse("db.c.updateOne({_id: 1}, {$set: {a: 1, 'b.c': [2]}})");
    let set = doc! {"$set": {"a": 1, "b.c": [2]}};
    assert_eq!(
        update.command,
        doc! {"update": "c", "updates": [{"q": {"_id": 1}, "u": set}]}
    );
    assert_eq!(update.reply, Reply::Changed);
    assert_eq!(
        command("db.c.deleteOne({_id: 1})"),
        doc! {"delete": "c", "deletes": [{"q": {"_id": 1}, "limit": 1}]}
    );
}

#[test]
fn writes_of_many_documents_and_replacements() {
    assert_eq!(
        command("db.c.insertMany([{a: 1}, {a: 2}])"),
        doc! {"insert": "c", "documents": [{"a": 1}, {"a": 2}]}
    );
    let update = command("db.c.updateMany({}, {$inc: {a: 1}}, {upsert: true})");
    let expected = doc! {"q": {}, "u": {"$inc": {"a": 1}}, "multi": true, "upsert": true};
    assert_eq!(update, doc! {"update": "c", "updates": [expected]});
    assert_eq!(
        command("db.c.replaceOne({_id: 1}, {a: 2})"),
        doc! {"update": "c", "updates": [{"q": {"_id": 1}, "u": {"a": 2}}]}
    );
    assert_eq!(
        command("db.c.deleteMany({a: 1})"),
        doc! {"delete": "c", "deletes": [{"q": {"a": 1}, "limit": 0}]}
    );
    for sql in [
        "db.c.insertMany([])",
        "db.c.insertMany({a: 1})",
        "db.c.replaceOne({}, {$set: {a: 1}})",
        "db.c.updateOne({}, {$set: {a: 1}}, {upser: true})",
        "db.c.deleteMany()",
    ] {
        refused(sql);
    }
}

#[test]
fn collections_and_indexes_have_their_commands() {
    let done = |sql: &str, expected: Document| {
        let statement = parse(sql);
        assert_eq!(
            (statement.command, statement.reply),
            (expected, Reply::Done)
        );
    };
    done(
        "db.c.createIndex({a: 1, 'b.c': -1}, {unique: true})",
        doc! {"createIndexes": "c",
        "indexes": [{"name": "a_1_b.c_-1", "key": {"a": 1, "b.c": -1}, "unique": true}]},
    );
    done(
        "db.c.createIndex({a: 'text'}, {name: 'n'})",
        doc! {"createIndexes": "c", "indexes": [{"name": "n", "key": {"a": "text"}}]},
    );
    done(
        "db.c.dropIndex('a_1')",
        doc! {"dropIndexes": "c", "index": "a_1"},
    );
    done(
        "db.c.dropIndexes()",
        doc! {"dropIndexes": "c", "index": "*"},
    );
    done("db.c.drop()", doc! {"drop": "c"});
    done(
        "db.createCollection('d', {capped: true, size: 10})",
        doc! {"create": "d", "capped": true, "size": 10},
    );
    assert_eq!(command("db.c.getIndexes()"), doc! {"listIndexes": "c"});
    refused("db.c.dropIndex('*')");
    refused("db.c.createIndex({})");
}

#[test]
fn an_update_that_would_replace_the_document_is_refused() {
    for update in ["{a: 1}", "{}", "{$set: {a: 1}, b: 2}", "5", "[1]"] {
        let (message, _) = refused(&format!("db.c.updateOne({{}}, {update})"));
        assert!(message.contains("$set"), "{message}");
    }
}

#[test]
fn what_is_not_supported_is_named_and_pointed_at() {
    let at = |sql: &str, name: &str, position: u32| {
        let (message, at) = refused(sql);
        assert!(message.contains(&format!("`{name}`")), "{message}");
        assert_eq!(at, Some(position), "{sql}");
    };
    at("db.c.mapReduce()", "mapReduce", 6);
    at("db['ñ'].mapReduce()", "mapReduce", 9);
    at("db.dropDatabase()", "dropDatabase", 4);
    at("db.c.find().explain()", "explain", 13);
    at("db.c.find().count().limit(1)", "limit", 21);
    at("db.c.findOne().sort({a: 1})", "sort", 16);
    at("db.c.aggregate([]).limit(1)", "limit", 20);
    at("db.c.find(1)", "find", 6);
    at("db.c.find({}, {}, {})", "find", 6);
    at("db.c.find().limit(1.5)", "limit", 13);
    at("db.c.find().sort()", "sort", 13);
    at("db.c.aggregate([1])", "aggregate", 6);
    at("db.c.deleteOne()", "deleteOne", 6);
    at("db.c.insertOne({}, {})", "insertOne", 6);
    at("db.c.distinct({})", "distinct", 6);
    at("db.getCollectionNames(1)", "getCollectionNames", 4);
    at("db.c.find({at: ISODate('2024-02-30')})", "2024-02-30", 6);
    assert_eq!(refused("db.c.find({a: })").1, Some(15));
}

#[test]
fn a_read_only_session_refuses_what_writes() {
    let read_only = |sql: &str| Statement::parse(sql, 10, true).map_err(|err| err.message);
    for (sql, name) in [
        ("db.c.insertOne({})", "insertOne"),
        ("db.c.updateOne({}, {$set: {a: 1}})", "updateOne"),
        ("db.c.deleteOne({})", "deleteOne"),
        ("db.c.deleteMany({})", "deleteMany"),
        ("db.c.createIndex({a: 1})", "createIndex"),
        ("db.c.drop()", "drop"),
        ("db.createCollection('d')", "createCollection"),
        ("db.c.aggregate([{$match: {}}, {$out: 'd'}])", "$out"),
        ("db.c.aggregate({$merge: {into: 'd'}})", "$merge"),
    ] {
        let expected = format!("the session is read-only: `{name}` was not sent");
        assert_eq!(read_only(sql), Err(expected));
        assert!(Statement::parse(sql, 10, false).is_ok(), "{sql}");
    }
    for sql in [
        "db.c.find({$out: 1})",
        "db.c.aggregate([{$match: {a: '$out'}}])",
    ] {
        assert!(read_only(sql).is_ok(), "{sql}");
    }
}
