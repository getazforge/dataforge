use df_driver_api::{IndexInfo, KeyInfo, Session, TableDetails};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;

use crate::support::{Fixture, open};

#[tokio::test]
async fn databases_are_listed_apart_from_the_servers_own() {
    let Some(mut fixture) = Fixture::new("databases").await else {
        return;
    };
    fixture.changed("insertOne({})").await;
    let listed = fixture.session.list_schemas().await.expect("the databases");
    assert!(listed.contains(&fixture.config.database));
    assert!(listed.is_sorted());
    let system = fixture.session.list_system_schemas().await.expect("them");
    assert!(system.contains(&"admin".to_owned()), "{system:?}");
    assert!(!system.iter().any(|name| listed.contains(name)));
    let list = "db.adminCommand({listDatabases: 1, nameOnly: true})";
    assert_eq!(fixture.session.take_sent()[1..], [list, list]);

    // One that holds nothing yet is not on the server, and is still where the session is.
    fixture.config.database = "df_it_nothing_here".to_owned();
    fixture.session = open(&fixture.config).await;
    let listed = fixture.session.list_schemas().await.expect("the databases");
    fixture.config.database = fixture.database.name().to_owned();
    assert!(listed.contains(&"df_it_nothing_here".to_owned()));
}

#[tokio::test]
async fn collections_and_views_are_listed_as_they_are_created() {
    let Some(mut fixture) = Fixture::new("listing").await else {
        return;
    };
    let schema = fixture.config.database.clone();
    let (name, view) = (fixture.name.clone(), format!("{}__view", fixture.name));
    let before = fixture.session.list_schema(&schema).await.expect("listed");
    assert!(!before.tables.iter().any(|table| table.name == name));

    // Another client's.
    let database = fixture.database.clone();
    database.create_collection(&name).await.expect("created");
    let created = database.create_collection(&view).view_on(&name);
    created.await.expect("the view is created");
    let after = fixture.session.list_schema(&schema).await.expect("listed");
    let tables: Vec<_> = after.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(tables.contains(&name.as_str()) && !tables.contains(&view.as_str()));
    assert!(tables.is_sorted());
    assert!(after.views.contains(&view));
    let system = |name: &str| name.starts_with("system.");
    assert!(!tables.iter().any(|name| system(name)));
    assert!(!after.views.iter().any(|name| system(name)));

    let all = fixture.session.execute("db.getCollectionNames()", 1000);
    let df_driver_api::ExecOutcome::Rows(all) = all.await.expect("the names") else {
        panic!("rows");
    };
    assert_eq!(all.columns[0].name, "name");
    assert!(all.rows.contains(&vec![Some(name)]));
    assert!(all.rows.is_sorted());
}

#[tokio::test]
async fn a_collection_is_described_by_a_sample() {
    let Some(mut fixture) = Fixture::new("describe").await else {
        return;
    };
    let (schema, name) = (fixture.config.database.clone(), fixture.name.clone());
    let missing = fixture.session.describe_table(&schema, &name).await;
    assert_eq!(missing, Ok(TableDetails::default()));

    let documents = [doc! {"_id": 1, "a": 1, "b": "x"}, doc! {"_id": 2, "b": 5}];
    let collection = fixture.collection();
    collection.insert_many(documents).await.expect("inserted");
    let unique = IndexOptions::builder().unique(true).build();
    let index = IndexModel::builder()
        .keys(doc! {"a": 1})
        .options(unique)
        .build();
    collection.create_index(index).await.expect("indexed");
    let details = fixture.session.describe_table(&schema, &name).await;
    let details = details.expect("described");
    let columns: Vec<_> = details
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str(), c.nullable))
        .collect();
    let expected = [
        ("_id", "int", false),
        ("a", "int", true),
        ("b", "mixed", true),
    ];
    assert_eq!(columns, expected);
    let id = KeyInfo {
        name: "_id_".to_owned(),
        columns: vec!["_id".to_owned()],
        primary: true,
    };
    assert_eq!(details.keys, [id]);
    let index = |name: &str| IndexInfo {
        name: name.to_owned(),
        unique: true,
    };
    assert_eq!(details.indexes, [index("_id_"), index("a_1")]);
}

#[tokio::test]
async fn a_view_and_an_empty_collection_are_described_too() {
    let Some(mut fixture) = Fixture::new("describe_view").await else {
        return;
    };
    let (schema, name) = (fixture.config.database.clone(), fixture.name.clone());
    let view = format!("{name}__view");
    let database = fixture.database.clone();
    database.create_collection(&name).await.expect("created");
    let empty = fixture.session.describe_table(&schema, &name).await;
    let empty = empty.expect("described");
    assert_eq!(empty.columns.len(), 1);
    assert_eq!(empty.columns[0].name, "_id");

    let documents = database.collection::<Document>(&name);
    documents.insert_one(doc! {"a": 1}).await.expect("inserted");
    let created = database.create_collection(&view).view_on(&name);
    created.await.expect("the view is created");
    let details = fixture.session.describe_table(&schema, &view).await;
    let details = details.expect("described");
    let names: Vec<_> = details.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["_id", "a"]);
    assert!(details.indexes.is_empty());
}
