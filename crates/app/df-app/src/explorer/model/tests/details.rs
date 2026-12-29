//! What a table holds: its columns, keys and indexes.

use df_core::ObjectKind;
use df_driver_api::{ColumnInfo, ForeignKey, IndexInfo, KeyInfo, TableDetails};
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use super::super::{Kind, PartKind, TreeModel, Unlisted, relation_id, schema_id};
use super::{labels, node, objects, schemas_of, source_model};

fn column(name: &str, type_name: &str, nullable: bool) -> ColumnInfo {
    ColumnInfo {
        name: name.into(),
        type_name: type_name.into(),
        nullable,
        enum_labels: Vec::new(),
    }
}

fn foreign_key(name: &str, column: &str, schema: &str) -> ForeignKey {
    ForeignKey {
        name: name.into(),
        columns: vec![column.into()],
        referenced_schema: schema.into(),
        referenced_table: "people".into(),
        referenced_columns: vec!["id".into()],
    }
}

fn details() -> TableDetails {
    TableDetails {
        columns: vec![
            column("id", "bigint", false),
            column("customer", "bigint", true),
        ],
        keys: vec![
            KeyInfo {
                name: "orders_pkey".into(),
                columns: vec!["id".into()],
                primary: true,
            },
            KeyInfo {
                name: "orders_once".into(),
                columns: vec!["customer".into(), "id".into()],
                primary: false,
            },
        ],
        foreign_keys: vec![
            foreign_key("here", "customer", "sales"),
            foreign_key("there", "customer", "hr"),
        ],
        indexes: vec![
            IndexInfo {
                name: "orders_pkey".into(),
                unique: true,
            },
            IndexInfo {
                name: "by_customer".into(),
                unique: false,
            },
        ],
        row_locator: None,
    }
}

fn orders() -> SharedString {
    relation_id("sales", "orders")
}

fn request(table: &str) -> Unlisted {
    Unlisted::Table {
        schema: "sales".into(),
        table: table.into(),
    }
}

/// [`source_model`] with the table `orders` expanded and asked for.
fn expanded() -> TreeModel {
    let mut model = source_model();
    model.expand(&schema_id("sales"));
    model.expand(&orders());
    assert_eq!(model.take_unlisted(), [request("orders")]);
    model
}

/// What `orders` holds in the tree.
fn held(model: &mut TreeModel) -> Vec<TreeItem> {
    let tables = &schemas_of(model)[0].children[0];
    tables.children[0].children.clone()
}

/// The rows of a folder: what each is and what follows its name.
fn rows(model: &TreeModel, folder: &TreeItem) -> Vec<(PartKind, String)> {
    let row = |item: &TreeItem| match model.kind(&item.id) {
        Kind::Part(part) => (part.kind, part.note.to_string()),
        kind => panic!("{kind:?} is not part of a table"),
    };
    folder.children.iter().map(row).collect()
}

#[test]
fn a_table_shows_its_columns_keys_and_indexes_once_they_arrive() {
    let mut model = expanded();
    assert_eq!(labels(&held(&mut model)), ["loading…", "partitions"]);

    model.set_details("sales", "orders", Ok(details()));

    let folders = held(&mut model);
    assert_eq!(
        labels(&folders),
        ["columns", "keys", "foreign keys", "indexes", "partitions"]
    );
    assert!(
        folders
            .iter()
            .all(|folder| model.kind(&folder.id) == Kind::Folder)
    );
    assert_eq!(labels(&folders[0].children), ["id", "customer"]);
    let text = str::to_owned;
    assert_eq!(
        rows(&model, &folders[0]),
        [
            (PartKind::Column { primary: true }, text("bigint not null")),
            (PartKind::Column { primary: false }, text("bigint")),
        ]
    );
    assert_eq!(
        rows(&model, &folders[1]),
        [
            (PartKind::Key { primary: true }, text("(id)")),
            (PartKind::Key { primary: false }, text("(customer, id)")),
        ]
    );
    assert_eq!(
        rows(&model, &folders[2]),
        [
            (PartKind::ForeignKey, text("(customer) → people (id)")),
            (PartKind::ForeignKey, text("(customer) → hr.people (id)")),
        ]
    );
    assert_eq!(
        rows(&model, &folders[3]),
        [
            (PartKind::Index, text("unique")),
            (PartKind::Index, text("")),
        ]
    );
    // A column is not an object: it has no menu and nothing opens it.
    let column = &folders[0].children[0].id;
    assert_eq!(model.node(column), None);
    assert!(!model.kind(column).opens());
}

#[test]
fn only_folders_with_something_in_them_are_shown() {
    let mut model = expanded();
    let columns_only = TableDetails {
        columns: vec![column("a", "text", true)],
        ..TableDetails::default()
    };
    model.set_details("sales", "orders", Ok(columns_only));
    assert_eq!(labels(&held(&mut model)), ["columns", "partitions"]);

    model.set_details("sales", "orders", Err("denied".into()));
    let held = held(&mut model);
    assert_eq!(labels(&held), ["error: denied", "partitions"]);
    assert_eq!(model.kind(&held[0].id), Kind::Failed);
}

#[test]
fn a_table_is_asked_for_once_and_again_when_its_schema_is_listed_again() {
    let mut model = expanded();
    model.set_details("sales", "orders", Ok(details()));
    model.collapse(&orders());
    model.expand(&orders());
    assert_eq!(model.take_unlisted(), []);

    // An open table keeps what it shows until the new answer.
    model.set_objects("sales", Ok(objects().into()));
    assert_eq!(labels(&held(&mut model))[0], "columns");
    assert_eq!(model.take_unlisted(), [request("orders")]);

    // A closed one is read again only when it is opened.
    model.collapse(&orders());
    model.set_objects("sales", Ok(objects().into()));
    assert_eq!(model.take_unlisted(), []);
    assert_eq!(labels(&held(&mut model)), ["partitions"]);
    model.expand(&orders());
    assert_eq!(model.take_unlisted(), [request("orders")]);
}

#[test]
fn a_new_schema_list_keeps_what_the_tables_hold() {
    let mut model = expanded();
    model.set_details("sales", "orders", Ok(details()));

    model.set_schemas(Ok(vec!["sales".into()]));

    assert_eq!(labels(&held(&mut model))[0], "columns");
    assert_eq!(model.take_unlisted(), []);
}

#[test]
fn the_filter_finds_tables_and_not_their_columns() {
    let mut model = expanded();
    model.set_details("sales", "orders", Ok(details()));

    model.set_filter("customer");
    assert!(schemas_of(&mut model).is_empty());

    model.set_filter("orders");
    assert_eq!(labels(&held(&mut model))[0], "columns");
}

#[test]
fn revealing_a_partition_opens_its_table() {
    let mut model = source_model();
    let parent = "orders".into();
    let partition = node(ObjectKind::Partition { parent }, "orders_2026");

    let id = model.reveal(&partition).expect("the partition is listed");

    assert_eq!(model.node(&id), Some(&partition));
    let partitions = held(&mut model).pop().expect("the partitions");
    assert!(partitions.is_expanded());
    assert_eq!(partitions.children[0].id, id);
    assert_eq!(model.take_unlisted(), [request("orders")]);
}
