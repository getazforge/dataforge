use std::sync::Arc;

use df_core::ObjectKind;
use df_driver_api::{RoutineEntry, RoutineKind, SchemaObjects, TableEntry};

use gpui_kit::component::tree::TreeItem;

use super::{Kind, Node, SOURCE, TreeModel, Unlisted, schema_id};
use crate::backend::SourceKey;

mod details;
mod shown;

fn node(kind: ObjectKind, name: &str) -> Node {
    Node {
        source: SourceKey::default(),
        kind,
        schema: "sales".into(),
        name: name.into(),
        routine: None,
    }
}

/// The open tree of a data source.
fn tree(name: &str, database: Option<&str>) -> TreeModel {
    let mut model = TreeModel::of(SourceKey::default(), name, database);
    model.expand(&SOURCE.into());
    model
}

fn labels(items: &[TreeItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_ref()).collect()
}

fn objects() -> SchemaObjects {
    SchemaObjects {
        tables: vec![TableEntry {
            name: "orders".into(),
            partitions: vec!["orders_2026".into()],
            partitioned: true,
        }],
        views: vec!["open_orders".into()],
        materialized_views: Vec::new(),
        routines: Vec::new(),
    }
}

#[test]
fn lists_a_schema_once_when_it_is_first_expanded() {
    let mut model = TreeModel::default();
    assert_eq!(labels(&model.items()), ["connecting…"]);
    model.set_schemas(Ok(vec!["sales".into()]));
    let id = model.items()[0].id.clone();
    model.expand(&id);
    assert_eq!(model.take_unlisted(), [Unlisted::Schema("sales".into())]);
    model.set_objects("sales", Ok(objects().into()));
    model.expand(&id);
    assert_eq!(model.take_unlisted(), []);

    let items = model.items();
    assert!(items[0].is_expanded());
    let groups = &items[0].children;
    assert_eq!(labels(groups), ["tables", "views"]);
}

#[test]
fn knows_the_object_behind_each_node() {
    let mut model = TreeModel::default();
    model.set_schemas(Ok(vec!["sales".into()]));
    model.set_objects(
        "sales",
        Ok(Arc::new(SchemaObjects {
            materialized_views: vec!["totals".into()],
            routines: ["integer", "text"]
                .map(|arguments| RoutineEntry {
                    name: "add".into(),
                    kind: RoutineKind::Function,
                    arguments: arguments.into(),
                })
                .into(),
            ..objects()
        })),
    );
    model.expand(&schema_id("sales"));

    let items = model.items();
    let schema = &items[0];
    let groups = &schema.children;
    let table = &groups[0].children[0];
    let object = |item: &TreeItem| model.node(&item.id).cloned();

    assert_eq!(object(schema), Some(node(ObjectKind::Schema, "sales")));
    assert_eq!(object(table), Some(node(ObjectKind::Table, "orders")));
    let partition = ObjectKind::Partition {
        parent: "orders".into(),
    };
    assert_eq!(
        object(&table.children[0].children[0]),
        Some(node(partition, "orders_2026"))
    );
    assert_eq!(
        object(&groups[1].children[0]),
        Some(node(ObjectKind::View, "open_orders"))
    );
    assert_eq!(
        object(&groups[2].children[0]),
        Some(node(ObjectKind::MaterializedView, "totals"))
    );
    // Both overloads are there, each as its own node with its own signature.
    let routines = &groups[3].children;
    assert_ne!(routines[0].id, routines[1].id);
    for (routine, arguments) in routines.iter().zip(["integer", "text"]) {
        let found = object(routine).expect("a routine");
        assert_eq!(
            (found.kind, found.name.as_str()),
            (ObjectKind::Routine, "add")
        );
        let entry = found.routine.expect("its catalog entry");
        assert_eq!(entry.arguments, arguments);
    }
    // A group is not an object.
    assert_eq!(object(&groups[0]), None);
}

#[test]
fn reveals_the_first_overload_of_a_routine_known_by_name() {
    let mut model = TreeModel::default();
    model.set_schemas(Ok(vec!["sales".into()]));
    let routines = ["integer", "text"].map(|arguments| RoutineEntry {
        name: "add".into(),
        kind: RoutineKind::Function,
        arguments: arguments.into(),
    });
    let objects = SchemaObjects {
        routines: routines.into(),
        ..objects()
    };
    model.set_objects("sales", Ok(objects.into()));

    let id = model.reveal(&node(ObjectKind::Routine, "add"));

    let found = id.and_then(|id| model.node(&id).cloned());
    let entry = found.and_then(|node| node.routine).expect("a routine");
    assert_eq!(entry.arguments, "integer");
}

#[test]
fn a_new_schema_list_keeps_what_was_listed() {
    let mut model = TreeModel::default();
    model.set_schemas(Ok(vec!["sales".into(), "old".into()]));
    model.set_objects("sales", Ok(objects().into()));
    model.expand(&schema_id("sales"));

    model.set_schemas(Ok(vec!["new".into(), "sales".into()]));

    let items = model.items();
    assert_eq!(labels(&items), ["new", "sales"]);
    assert_eq!(labels(&items[0].children), ["loading…"]);
    assert_eq!(labels(&items[1].children), ["tables", "views"]);
}

#[test]
fn shows_the_server_error() {
    let mut model = TreeModel::default();
    model.set_schemas(Err("refused".into()));
    assert_eq!(labels(&model.items()), ["error: refused"]);
}

/// `sales`, listed, and `audit`, not listed yet, in `shop` under the data source `pg`.
fn source_model() -> TreeModel {
    let mut model = tree("pg", Some("shop"));
    model.set_schemas(Ok(vec!["sales".into(), "audit".into()]));
    model.set_objects("sales", Ok(objects().into()));
    model
}

/// The schemas' items of a model with a data source and a database.
fn schemas_of(model: &mut TreeModel) -> Vec<TreeItem> {
    model.items()[0].children[0].children.clone()
}

#[test]
fn the_data_source_holds_the_database_and_each_node_knows_its_kind() {
    let mut model = source_model();
    model.expand(&schema_id("sales"));
    model.expand(&schema_id("audit"));
    let items = model.items();
    assert_eq!(labels(&items), ["pg"]);
    assert!(items[0].is_expanded());
    let database = &items[0].children[0];
    assert_eq!(labels(&items[0].children), ["shop"]);
    assert!(database.is_expanded());
    let schemas = &database.children;
    assert_eq!(labels(schemas), ["sales", "audit"]);

    let tables = &schemas[0].children[0];
    let table = &tables.children[0];
    let kinds = [&items[0], database, &schemas[0], tables, table];
    assert_eq!(
        kinds.map(|item| model.kind(&item.id)),
        [
            Kind::Source,
            Kind::Database,
            Kind::Object(ObjectKind::Schema),
            Kind::Folder,
            Kind::Object(ObjectKind::Table),
        ]
    );
    assert_eq!(model.kind(&schemas[1].children[0].id), Kind::Waiting);
    model.set_objects("audit", Err("denied".into()));
    let failed = schemas_of(&mut model)[1].children[0].id.clone();
    assert_eq!(model.kind(&failed), Kind::Failed);
}

#[test]
fn a_closed_schema_does_not_build_what_it_holds() {
    let mut model = source_model();
    assert_eq!(labels(&schemas_of(&mut model)[0].children), ["loading…"]);

    model.expand(&schema_id("sales"));

    let schemas = schemas_of(&mut model);
    assert_eq!(labels(&schemas[0].children), ["tables", "views"]);
    assert_eq!(model.take_unlisted(), []);
}

#[test]
fn the_schemas_nobody_expanded_are_asked_for_once_each() {
    let mut model = source_model();
    model.set_hidden(["audit".to_owned()].into());
    assert_eq!(model.take_unasked(), None);

    model.set_hidden(Default::default());
    assert_eq!(model.take_unasked().as_deref(), Some("audit"));
    assert_eq!(model.take_unasked(), None);
    model.expand(&schema_id("audit"));
    assert_eq!(model.take_unlisted(), []);
}

#[test]
fn an_engine_without_databases_lists_the_schemas_under_the_source() {
    let mut model = tree("my", None);
    model.set_schemas(Ok(vec!["shop".into(), "test".into()]));
    assert_eq!(labels(&model.items()[0].children), ["shop", "test"]);
}

#[test]
fn a_filter_opens_a_closed_data_source_and_database() {
    let mut model = source_model();
    for id in ["source", "database"] {
        model.collapse(&id.into());
    }
    assert!(!model.items()[0].is_expanded());

    model.set_filter("orders");

    let items = model.items();
    assert!(items[0].is_expanded() && items[0].children[0].is_expanded());
}

#[test]
fn the_filter_shows_and_opens_only_what_it_finds() {
    let mut model = source_model();
    model.set_filter(" OPEN ");
    let schemas = schemas_of(&mut model);
    assert_eq!(labels(&schemas), ["sales"]);
    assert!(schemas[0].is_expanded());
    assert_eq!(labels(&schemas[0].children), ["views"]);
    assert!(schemas[0].children[0].is_expanded());

    // A partition brings its table along.
    model.set_filter("2026");
    let tables = schemas_of(&mut model)[0].children[0].clone();
    assert_eq!(labels(&tables.children), ["orders"]);
    let partitions = &tables.children[0].children[0];
    assert!(tables.children[0].is_expanded() && partitions.is_expanded());
    assert_eq!(labels(&partitions.children), ["orders_2026"]);

    // A schema's own name finds it even before it is listed.
    model.set_filter("aud");
    assert_eq!(labels(&schemas_of(&mut model)), ["audit"]);

    model.set_filter("");
    let schemas = schemas_of(&mut model);
    assert_eq!(labels(&schemas), ["sales", "audit"]);
    assert!(!schemas[0].is_expanded());
}

#[test]
fn collapsing_all_leaves_the_schemas_in_sight() {
    let mut model = source_model();
    let schema = schemas_of(&mut model)[0].id.clone();
    model.expand(&schema);
    assert!(schemas_of(&mut model)[0].is_expanded());

    model.collapse_all();

    let items = model.items();
    let database = &items[0].children[0];
    assert!(items[0].is_expanded() && database.is_expanded());
    assert!(!database.children[0].is_expanded());
}
