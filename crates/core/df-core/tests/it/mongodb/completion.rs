//! Completing names in an expression.

use df_core::Explorer;
use df_core::completion::{Suggestion, SuggestionKind, complete_documents};

use super::support::{Fixture, open};

/// What is offered at the `|` of `marked`, where the typed word starts.
async fn offered(explorer: &mut Explorer, database: &str, marked: &str) -> Vec<Suggestion> {
    let word = marked.find('|').expect("the caret is marked");
    let text = marked.replacen('|', "", 1);
    let found = complete_documents(&text, word, database, explorer).await;
    found.expect("the database is readable")
}

#[tokio::test]
async fn offers_collections_methods_and_the_fields_of_a_sample() {
    let Some(mut stored) = Fixture::new("core_complete").await else {
        return;
    };
    stored
        .changed("insertOne({_id: 1, name: 'a', 'unit price': 2})")
        .await;
    let (name, database) = (stored.name.clone(), stored.config.database.clone());
    let mut explorer = Explorer::new(Box::new(open(&stored.config).await));

    let found = offered(&mut explorer, &database, "db.|").await;
    let collection = found.iter().find(|s| s.name == name).expect("listed");
    assert_eq!(collection.kind, SuggestionKind::Collection);
    assert!(found.iter().any(|s| s.name == "getCollectionNames"));

    let marked = format!("db.{name}.|");
    let methods = offered(&mut explorer, &database, &marked).await;
    assert!(methods.iter().any(|s| s.name == "deleteMany"));

    let marked = format!("db.{name}.find({{|");
    let fields = offered(&mut explorer, &database, &marked).await;
    let fields: Vec<_> = fields
        .iter()
        .map(|s| (s.name.as_str(), s.insert.as_str()))
        .collect();
    let expected = [
        ("_id", "_id"),
        ("name", "name"),
        ("unit price", "\"unit price\""),
    ];
    assert_eq!(fields, expected);

    let marked = "db.df_it_core_complete_missing.find({|";
    assert!(offered(&mut explorer, &database, marked).await.is_empty());
}
