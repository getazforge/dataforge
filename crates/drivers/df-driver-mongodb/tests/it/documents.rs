use df_driver_api::{ExecOutcome, RowSet, Session};
use df_sql::mongo::{self, Value};
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{
    Binary, Bson, DateTime, Decimal128, Document, JavaScriptCodeWithScope, Regex, Timestamp, Uuid,
    doc, oid::ObjectId,
};

use crate::support::Fixture;

fn columns(set: &RowSet) -> Vec<(&str, &str)> {
    set.columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str()))
        .collect()
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[tokio::test]
async fn documents_are_rows_with_the_fields_of_them_all() {
    let Some(mut fixture) = Fixture::new("find").await else {
        return;
    };
    assert_eq!(fixture.rows("find()").await, RowSet::default());
    let documents = [
        doc! {"_id": 1, "name": "a", "n": 5, "tags": ["x", 1]},
        doc! {"_id": 2, "n": "5", "at": DateTime::from_millis(0), "in": {"b": 1_i64}},
        doc! {"_id": 3, "name": Bson::Null, "n": 5_i64},
    ];
    let inserted = fixture.collection().insert_many(documents).await;
    inserted.expect("inserted");
    let set = fixture.rows("find().sort({_id: 1})").await;
    let expected = [
        ("_id", "int"),
        ("name", "string"),
        ("n", "mixed"),
        ("tags", "array"),
        ("at", "date"),
        ("in", "object"),
    ];
    assert_eq!(columns(&set), expected);
    let date = some("1970-01-01T00:00:00Z");
    let nested = some(r#"{"b":{"$numberLong":"1"}}"#);
    let expected = [
        vec![
            some("1"),
            some("a"),
            some("5"),
            some(r#"["x",1]"#),
            None,
            None,
        ],
        vec![some("2"), None, some("\"5\""), None, date, nested],
        vec![some("3"), None, some("Long(\"5\")"), None, None, None],
    ];
    assert_eq!(set.rows, expected);
}

#[tokio::test]
async fn pages_say_whether_there_is_more() {
    let Some(mut fixture) = Fixture::new("paging").await else {
        return;
    };
    let documents = (0..1200).map(|n| doc! {"_id": n});
    let inserted = fixture.collection().insert_many(documents).await;
    inserted.expect("inserted");
    let mut page = async |calls: &str, max_rows| match fixture.run(calls, max_rows).await {
        Ok(ExecOutcome::Rows(set)) => {
            let first = set.rows.first().and_then(|row| row[0].clone());
            (first, set.rows.len(), set.has_more)
        }
        other => panic!("`{calls}` gave {other:?}"),
    };
    let sorted = "find({}).sort({_id: 1})";
    let next = format!("{sorted}.skip(500).limit(501)");
    assert_eq!(page(&next, 500).await, (some("500"), 500, true));
    let last = format!("{sorted}.skip(1000).limit(501)");
    assert_eq!(page(&last, 500).await, (some("1000"), 200, false));
    let all = format!("{sorted}.limit(0)");
    assert_eq!(page(&all, 1200).await, (some("0"), 1200, false));
    let negative = format!("{sorted}.limit(-3)");
    assert_eq!(page(&negative, 500).await, (some("0"), 3, false));
    let stages = "aggregate([{$sort: {_id: -1}}])";
    assert_eq!(page(stages, 700).await, (some("1199"), 700, true));
    assert_eq!(page(stages, usize::MAX).await, (some("1199"), 1200, false));
    assert_eq!(page("findOne({_id: 7})", 500).await, (some("7"), 1, false));
    assert_eq!(page("distinct('_id')", 10).await, (some("0"), 10, true));
}

#[tokio::test]
async fn counts_and_distinct_values_are_one_column() {
    let Some(mut fixture) = Fixture::new("counts").await else {
        return;
    };
    let zero = fixture.rows("countDocuments()").await;
    assert_eq!(zero.rows, [vec![some("0")]]);
    let documents = [doc! {"a": 1}, doc! {"a": 2}, doc! {"a": 2}];
    let inserted = fixture.collection().insert_many(documents).await;
    inserted.expect("inserted");
    for (calls, count) in [
        ("countDocuments({a: 2})", "2"),
        ("countDocuments()", "3"),
        ("estimatedDocumentCount()", "3"),
        ("find({a: 1}).count()", "1"),
    ] {
        let set = fixture.rows(calls).await;
        assert_eq!(columns(&set), [("count", "long")], "{calls}");
        assert_eq!(set.rows, [vec![some(count)]], "{calls}");
    }
    let set = fixture.rows("distinct('a', {a: {$gt: 0}})").await;
    assert_eq!(columns(&set), [("a", "int")]);
    assert_eq!(set.rows, [vec![some("1")], vec![some("2")]]);
}

#[tokio::test]
async fn an_update_changes_its_fields_and_keeps_their_types() {
    let Some(mut fixture) = Fixture::new("update").await else {
        return;
    };
    let stored = doc! {"_id": 1, "n": 1, "s": "a", "tags": ["a"], "other": 1.5};
    let inserted = fixture.collection().insert_one(stored).await;
    inserted.expect("inserted");
    fixture.session.take_sent();
    let update = "updateOne({_id: 1}, {$set: {n: 7, s: \"7\", tags: [\"a\", 2, Long(\"3\")]}})";
    assert_eq!(fixture.changed(update).await, 1);
    assert_eq!(fixture.session.take_sent(), [fixture.sql(update)]);
    let found = fixture.collection().find_one(doc! {"_id": 1}).await;
    let expected = doc! {
        "_id": 1, "n": 7, "s": "7", "tags": ["a", 2, 3_i64], "other": 1.5,
    };
    assert_eq!(found.expect("read"), Some(expected));
    // The document was found, though nothing in it changed.
    assert_eq!(fixture.changed(update).await, 1);
    let missing = "updateOne({_id: 2}, {$set: {n: 7}})";
    assert_eq!(fixture.changed(missing).await, 0);
}

#[tokio::test]
async fn one_document_is_inserted_and_deleted() {
    let Some(mut fixture) = Fixture::new("insert").await else {
        return;
    };
    assert_eq!(fixture.changed("insertOne({a: 1})").await, 1);
    assert_eq!(fixture.changed("insertOne({a: 1})").await, 1);
    let set = fixture.rows("find()").await;
    assert_eq!(columns(&set), [("_id", "objectId"), ("a", "int")]);
    assert_eq!(fixture.changed("deleteOne({a: 1})").await, 1);
    assert_eq!(fixture.changed("deleteOne({a: 2})").await, 0);
    assert_eq!(fixture.rows("find()").await.rows.len(), 1);
}

fn every_type() -> Document {
    let binary = |subtype, bytes: &[u8]| Binary {
        subtype,
        bytes: bytes.to_vec(),
    };
    doc! {
        "bool": true,
        "int": -5,
        "long": 5_i64,
        "large_long": i64::MIN,
        "double": 5.0,
        "infinity": f64::NEG_INFINITY,
        "decimal": "1.10E+40".parse::<Decimal128>().expect("a decimal"),
        "string": "5\n\"\\ ñ",
        "object_id": ObjectId::from_bytes([171; 12]),
        "date": DateTime::from_millis(1_714_979_289_120),
        "far_date": DateTime::from_millis(i64::MAX),
        "uuid": Uuid::from_bytes([200; 16]),
        "old_uuid": binary(BinarySubtype::UuidOld, &[1; 16]),
        "binary": binary(BinarySubtype::Generic, &[0, 255, 254]),
        "old_binary": binary(BinarySubtype::BinaryOld, &[1, 2, 3, 4]),
        "own_binary": binary(BinarySubtype::UserDefined(200), &[1]),
        "regex": Regex {
            pattern: "^a/[b]\\d".try_into().expect("no NUL"),
            options: "im".try_into().expect("no NUL"),
        },
        "timestamp": Timestamp { time: 7, increment: 8 },
        "min": Bson::MinKey,
        "max": Bson::MaxKey,
        "array": [1, 2_i64, 3.0, Bson::Null, []],
        "object": {"z": {}, "a.b": 1, "é": DateTime::from_millis(-1)},
    }
}

#[tokio::test]
async fn every_type_is_written_back_from_its_cell_as_it_was() {
    let Some(mut fixture) = Fixture::new("types").await else {
        return;
    };
    let mut stored = every_type();
    stored.insert("_id", 1);
    let collection = fixture.collection();
    collection.insert_one(&stored).await.expect("inserted");
    let set = fixture.rows("find({_id: 1})").await;
    assert_eq!(set.columns.len(), stored.len());
    for (column, cell) in set.columns.iter().zip(&set.rows[0]).skip(1) {
        let cell = cell.as_deref().expect("a value");
        let value = Value::from_cell(cell, &column.type_name);
        let value = value.unwrap_or_else(|err| panic!("{}: {err}", column.name));
        let set = Value::Object(vec![(column.name.clone(), value)]);
        let update = format!("updateOne({{_id: 2}}, {{$set: {}}})", set.shell());
        if column.name == "bool" {
            assert_eq!(fixture.changed("insertOne({_id: 2})").await, 1);
        }
        assert_eq!(fixture.changed(&update).await, 1, "{update}");
    }
    let copy = collection.find_one(doc! {"_id": 2}).await.expect("read");
    let mut copy = copy.expect("the copy");
    copy.insert("_id", 1);
    for (name, value) in &stored {
        assert_eq!(copy.get(name), Some(value), "{name}");
    }
    assert_eq!(copy.len(), stored.len());
}

#[tokio::test]
async fn a_type_that_cannot_be_written_is_shown_and_refused_when_edited() {
    let Some(mut fixture) = Fixture::new("rare_types").await else {
        return;
    };
    let stored = doc! {
        "_id": 1,
        "code": Bson::JavaScriptCode("f()".to_owned()),
        "scoped": Bson::JavaScriptCodeWithScope(JavaScriptCodeWithScope {
            code: "g()".to_owned(),
            scope: doc! {"x": 1},
        }),
        "symbol": Bson::Symbol("s".to_owned()),
        "undefined": Bson::Undefined,
    };
    let inserted = fixture.collection().insert_one(stored).await;
    inserted.expect("inserted");
    let set = fixture.rows("find()").await;
    let cells: Vec<_> = set.rows[0][1..].iter().flatten().collect();
    let expected = [
        r#"{"$code":"f()"}"#,
        r#"{"$code":"g()","$scope":{"x":1}}"#,
        r#"{"$symbol":"s"}"#,
        r#"{"$undefined":true}"#,
    ];
    assert_eq!(cells, expected);
    for cell in cells {
        assert!(Value::from_cell(cell, "object").is_err(), "{cell}");
    }
}

#[tokio::test]
async fn a_collection_of_another_database_and_with_any_name_is_reached() {
    let Some(mut fixture) = Fixture::new("names").await else {
        return;
    };
    let name = format!("{}__a.b \"c\"", fixture.name);
    let collection = mongo::collection(&fixture.config.database, &name);
    fixture.config.database = "test".to_owned();
    fixture.session = crate::support::open(&fixture.config).await;
    fixture.config.database = fixture.database.name().to_owned();
    let insert = format!("{collection}.insertOne({{_id: 1}});");
    let inserted = fixture.session.execute(&insert, 1).await;
    assert_eq!(inserted, Ok(ExecOutcome::Command { rows_affected: 1 }));
    let stored = fixture.database.collection::<Document>(&name);
    assert_eq!(stored.count_documents(doc! {}).await.expect("counted"), 1);
}
