//! Reading and editing documents through the grid.

use df_core::{CoreError, TableGrid};
use df_driver_api::Engine;
use mongodb::bson::doc;

use super::support::{Fixture, open};

/// A collection of the test's own with `documents`; `None` skips the test.
async fn stored(test: &str, documents: &[&str]) -> Option<Fixture> {
    let mut stored = Fixture::new(test).await?;
    for document in documents {
        stored.changed(&format!("insertOne({document})")).await;
    }
    Some(stored)
}

async fn grid(stored: &Fixture, page_size: usize) -> TableGrid {
    let session = Box::new(open(&stored.config).await);
    let database = &stored.config.database;
    let grid = TableGrid::open(session, Engine::MongoDb, database, &stored.name, page_size);
    grid.await.unwrap()
}

fn some(cells: &[&str]) -> Vec<Option<String>> {
    cells.iter().map(|cell| Some((*cell).to_owned())).collect()
}

fn header(grid: &TableGrid) -> Vec<(&str, &str)> {
    let columns = grid.window().columns.iter();
    columns
        .map(|c| (c.name.as_str(), c.type_name.as_str()))
        .collect()
}

#[tokio::test]
async fn two_cells_of_a_document_are_one_update() {
    let documents = [
        "{_id: 1, name: 'before', qty: 5, tags: ['a']}",
        "{_id: 2, name: 'other'}",
    ];
    let Some(mut stored) = stored("core_update", &documents).await else {
        return;
    };
    let mut grid = grid(&stored, 100).await;
    grid.take_sent();
    grid.edit_cell(0, "name", Some("it's".into())).unwrap();
    grid.edit_cell(0, "qty", Some("9".into())).unwrap();
    grid.edit_cell(0, "tags", Some("[\n  \"a\",\n  2\n]".into()))
        .unwrap();
    grid.submit().await.unwrap();

    let sent = grid.take_sent();
    let updates = sent.iter().filter(|s| s.contains("updateOne")).count();
    assert_eq!(updates, 1, "{sent:?}");
    // Matched by value and by type.
    let same = "countDocuments({_id: 1, name: \"it's\", qty: {$type: 'int', $eq: 9}, \
                tags: {$eq: ['a', 2]}})";
    assert_eq!(stored.rows(same).await.rows, [some(&["1"])]);
    let untouched = "countDocuments({_id: 2, name: 'other', qty: {$exists: false}})";
    assert_eq!(stored.rows(untouched).await.rows, [some(&["1"])]);
}

#[tokio::test]
async fn inserts_and_deletes_documents() {
    let documents = [
        "{_id: ObjectId('65a000000000000000000001'), name: 'a', 'a.b': 1}",
        "{_id: ObjectId('65a000000000000000000002'), name: 'b'}",
    ];
    let Some(mut stored) = stored("core_insert", &documents).await else {
        return;
    };
    let mut grid = grid(&stored, 100).await;
    grid.delete_row(0).unwrap();
    // As a copy of a row, which has a cell for every column.
    let copy = vec![("name".into(), Some("c".into())), ("a.b".into(), None)];
    grid.insert_row(copy).unwrap();
    grid.submit().await.unwrap();

    let names = stored.rows("find({}, {_id: 0}).sort({name: 1})").await.rows;
    assert_eq!(names, [some(&["b"]), some(&["c"])]);
    let own_ids = "countDocuments({_id: {$type: 'objectId'}})";
    assert_eq!(stored.rows(own_ids).await.rows, [some(&["2"])]);
}

/// Opening a collection samples 100 documents, and a page reads one more than it shows: what
/// is after them is news to the grid.
#[tokio::test]
async fn pages_share_a_header_and_a_mixed_column_keeps_each_type() {
    let Some(mut stored) = stored("core_pages", &[]).await else {
        return;
    };
    let sampled = (1..=101).map(|id| doc! {"_id": id, "code": 7});
    let last = doc! {"_id": 102, "code": "7", "extra": true};
    let documents = sampled.chain([last]);
    stored.collection().insert_many(documents).await.unwrap();
    let mut grid = grid(&stored, 100).await;
    assert_eq!(header(&grid), [("_id", "int"), ("code", "int")]);
    grid.edit_cell(0, "code", Some("8".into())).unwrap();

    grid.goto_row(101).await.unwrap();
    assert_eq!(
        header(&grid),
        [("_id", "int"), ("code", "mixed"), ("extra", "bool")]
    );
    let shown = grid.window().rows.last();
    assert_eq!(shown, Some(&some(&["102", "\"7\"", "true"])));
    grid.submit().await.unwrap();

    let kept = "countDocuments({_id: 1, code: {$type: 'int', $eq: 8}})";
    assert_eq!(stored.rows(kept).await.rows, [some(&["1"])]);
}

#[tokio::test]
async fn what_the_server_kept_is_not_sent_again() {
    let Some(mut stored) = stored("core_partly", &["{_id: 1, n: 1}", "{_id: 2, n: 2}"]).await
    else {
        return;
    };
    let mut grid = grid(&stored, 100).await;
    grid.edit_cell(0, "n", Some("10".into())).unwrap();
    grid.edit_cell(1, "n", Some("20".into())).unwrap();
    stored.changed("deleteOne({_id: 2})").await;

    let error = grid.submit().await.unwrap_err();

    let partly = matches!(
        error,
        CoreError::PartlySubmitted {
            kept: 1,
            total: 2,
            ..
        }
    );
    assert!(partly, "{error:?}");
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.window().rows, [some(&["1", "10"])]);
}
