//! Writes of many documents, and what makes and drops collections and indexes.

use df_driver_api::{ErrorKind, ExecOutcome, Session};

use crate::support::Fixture;

#[tokio::test]
async fn many_documents_are_written_replaced_and_deleted() {
    let Some(mut fixture) = Fixture::new("many").await else {
        return;
    };
    let insert = "insertMany([{_id: 1, a: 1}, {_id: 2, a: 1}, {_id: 3, a: 2}])";
    assert_eq!(fixture.changed(insert).await, 3);
    let update = "updateMany({a: 1}, {$inc: {a: 10}})";
    assert_eq!(fixture.changed(update).await, 2);
    let upsert = "updateOne({_id: 4}, {$set: {a: 4}}, {upsert: true})";
    assert_eq!(fixture.changed(upsert).await, 1);
    assert_eq!(fixture.changed("replaceOne({_id: 4}, {b: 1})").await, 1);
    let replaced = fixture.rows("find({_id: 4})").await;
    let names: Vec<_> = replaced.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["_id", "b"]);

    // Of several documents, those before the one that fails stay.
    let partly = fixture.run("insertMany([{_id: 5}, {_id: 1}, {_id: 6}])", 10);
    let err = partly.await.expect_err("a duplicate");
    assert_eq!(err.code.as_deref(), Some("11000"));
    assert!(
        err.message.ends_with("(1 written before the failure)"),
        "{err}"
    );

    assert_eq!(fixture.changed("deleteMany({a: 11})").await, 2);
    assert_eq!(fixture.changed("deleteMany({})").await, 3);
    assert!(fixture.rows("find()").await.rows.is_empty());
}

#[tokio::test]
async fn indexes_and_collections_are_made_and_dropped() {
    let Some(mut fixture) = Fixture::new("schema").await else {
        return;
    };
    let create = format!("db.createCollection('{}')", fixture.name);
    let done = Ok(ExecOutcome::Command { rows_affected: 0 });
    assert_eq!(fixture.session.execute(&create, 1).await, done);
    // The server takes the same collection twice, but not as something else.
    let capped = create.replace(')', ", {capped: true, size: 100})");
    let again = fixture.session.execute(&capped, 1).await;
    assert_eq!(again.map_err(|err| err.code), Err(Some("48".to_owned())));

    fixture
        .changed("createIndex({a: 1, b: -1}, {unique: true})")
        .await;
    fixture
        .changed("createIndex({c: 'text'}, {name: 'words'})")
        .await;
    assert_eq!(
        index_names(&mut fixture).await,
        ["_id_", "a_1_b_-1", "words"]
    );
    fixture.changed("dropIndex({a: 1, b: -1})").await;
    assert_eq!(index_names(&mut fixture).await, ["_id_", "words"]);
    fixture.changed("dropIndexes()").await;
    assert_eq!(index_names(&mut fixture).await, ["_id_"]);
    let missing = fixture.run("dropIndex('nope')", 1).await;
    assert_eq!(missing.map_err(|err| err.kind), Err(ErrorKind::Server));

    fixture.changed("drop()").await;
    let names = fixture.database.list_collection_names().await;
    assert!(!names.expect("the names").contains(&fixture.name));
}

async fn index_names(fixture: &mut Fixture) -> Vec<String> {
    let set = fixture.rows("getIndexes()").await;
    let at = set.columns.iter().position(|c| c.name == "name");
    let at = at.expect("every index has a name");
    let mut names: Vec<_> = set.rows.iter().filter_map(|row| row[at].clone()).collect();
    names.sort_unstable();
    names
}
