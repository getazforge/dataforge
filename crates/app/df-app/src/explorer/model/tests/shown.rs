//! Hidden schemas, and what is around a node.

use df_core::ObjectKind;
use df_driver_api::TableDetails;

use super::{TreeModel, Unlisted, labels, node, objects, tree};
use crate::explorer::model::{relation_id, schema_id};

fn model() -> TreeModel {
    let mut model = tree("pg", Some("shop"));
    model.set_schemas(Ok(vec!["audit".into(), "sales".into()]));
    model.set_objects("sales", Ok(objects().into()));
    model
}

fn hide(names: &[&str], model: &mut TreeModel) {
    model.set_hidden(names.iter().map(|name| name.to_string()).collect());
}

fn shown(model: &mut TreeModel) -> Vec<String> {
    let items = model.items();
    let schemas = &items[0].children[0].children;
    labels(schemas).into_iter().map(str::to_owned).collect()
}

#[test]
fn a_hidden_schema_is_asked_for_only_once_it_is_shown() {
    let mut model = model();
    model.expand(&schema_id("audit"));
    hide(&["audit", "gone"], &mut model);

    assert_eq!(shown(&mut model), ["sales"]);
    assert_eq!(model.schema_counts(), Some((1, 2)));
    assert_eq!(model.take_unlisted(), []);

    hide(&["sales"], &mut model);
    assert_eq!(model.take_unlisted(), [Unlisted::Schema("audit".into())]);

    hide(&["audit", "sales"], &mut model);
    assert_eq!(shown(&mut model), ["all schemas hidden"]);
}

#[test]
fn expanding_all_asks_for_nothing() {
    let mut model = model();
    model.expand_all();
    assert_eq!(model.take_unlisted(), []);
    let open = |model: &mut TreeModel| {
        let sales = model.items()[0].children[0].children[1].clone();
        (
            sales.is_expanded(),
            sales.children[0].is_expanded(),
            sales.children[0].children[0].is_expanded(),
        )
    };
    assert_eq!(open(&mut model), (true, true, false));

    model.expand(&relation_id("sales", "orders"));
    assert_eq!(model.take_unlisted().len(), 1);
    let details = TableDetails {
        indexes: vec![df_driver_api::IndexInfo {
            name: "i".into(),
            unique: false,
        }],
        ..Default::default()
    };
    model.set_details("sales", "orders", Ok(details));
    model.collapse_all();
    model.expand_all();
    assert_eq!(open(&mut model), (true, true, true));
}

#[test]
fn a_node_knows_its_schema_and_its_table() {
    let mut model = model();
    model.expand(&schema_id("sales"));
    model.items();
    let table = relation_id("sales", "orders");
    let column = String::from("d\u{1f}sales\u{1f}orders\u{1f}columns\u{1f}id").into();
    let view = relation_id("sales", "open_orders");
    let folder = String::from("g\u{1f}sales\u{1f}orders").into();
    let table_name = |id| model.table_of(id).map(|node| node.name.as_str());

    assert_eq!(table_name(&table), Some("orders"));
    assert_eq!(table_name(&column), Some("orders"));
    assert_eq!(table_name(&view), None);
    assert_eq!(table_name(&folder), None);
    assert_eq!(model.schema_of(&column), Some("sales"));
    assert_eq!(model.schema_of(&"database".into()), None);
}

#[test]
fn finds_a_relation_of_any_kind_by_its_name() {
    let model = model();
    let partition = ObjectKind::Partition {
        parent: "orders".into(),
    };
    let cases = [
        ("orders", ObjectKind::Table),
        ("orders_2026", partition),
        ("open_orders", ObjectKind::View),
    ];
    for (name, kind) in cases {
        assert_eq!(model.relation("sales", name), Some(node(kind, name)));
    }
    assert_eq!(model.relation("audit", "orders"), None);
}
