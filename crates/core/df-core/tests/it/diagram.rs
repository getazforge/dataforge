//! What the diagram tests of several engines share.

use df_core::diagram::Described;
use df_core::{Diagram, Explorer, ObjectKind};
use df_driver_api::Session;

/// The cards of a schema without views are those that the explorer's read of each table
/// gives, but for the labels of an enum, which no card shows.
pub(crate) async fn same_cards_as_table_by_table(session: Box<dyn Session>, schema: &str) {
    let mut explorer = Explorer::new(session);
    let loaded = Diagram::load(&mut explorer, schema).await.unwrap();
    let listed = explorer.schema(schema).await.unwrap().tables.clone();
    let mut tables = Vec::new();
    for entry in listed {
        let read = Described::read(&mut explorer, schema, entry.name, ObjectKind::Table).await;
        let mut read = read.unwrap();
        for column in &mut read.details.columns {
            column.enum_labels.clear();
        }
        tables.push(read);
    }
    let one_by_one = Diagram::from_tables(schema, tables);

    assert_eq!(loaded.edges(), one_by_one.edges());
    assert_eq!(loaded.nodes().len(), one_by_one.nodes().len());
    for (loaded, read) in loaded.nodes().iter().zip(one_by_one.nodes()) {
        assert_eq!(loaded.table, read.table);
        assert_eq!(loaded.columns, read.columns, "{}", read.table);
        assert_eq!(loaded.primary_key, read.primary_key, "{}", read.table);
        assert_eq!(loaded.comments, read.comments, "{}", read.table);
    }
}
