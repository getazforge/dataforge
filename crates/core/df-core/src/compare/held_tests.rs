//! What goes out of the script with a left out column.

use df_driver_api::{ColumnDefault, ConstraintDefinition};

use super::tests::{column, comparison, index, table};
use super::*;

#[test]
fn an_index_is_left_out_with_a_column_it_uses() {
    let id = || column("id", "integer", true);
    let text = |name: &str| column(name, "text", false);
    for elements in [
        "(price)",
        "(id, \"price\" DESC)",
        "(lower((price)::text))",
        "(id) INCLUDE (price)",
        "(id) WHERE (price IS NOT NULL)",
    ] {
        let mut comparison = comparison(
            vec![table(
                "t",
                &[id(), text("price")],
                &[index("on_price", elements), index("on_id", "(id)")],
            )],
            vec![table("t", &[id()], &[])],
        );
        comparison.left_out.insert(0);
        assert_eq!(
            comparison.statements(true),
            ["create index on_id on b.t (id)"],
            "missing column, {elements}"
        );
        comparison.left_out.clear();
        assert_eq!(comparison.statements(true).len(), 3, "{elements}");

        let mut comparison = super::tests::comparison(
            vec![table("t", &[id()], &[])],
            vec![table(
                "t",
                &[id(), text("price")],
                &[index("on_price", elements), index("on_id", "(id)")],
            )],
        );
        comparison.left_out.insert(0);
        assert_eq!(
            comparison.statements(true),
            ["drop index b.on_id"],
            "extra column, {elements}"
        );
    }
}

#[test]
fn a_name_that_is_not_the_column_holds_no_index() {
    let id = || column("id", "integer", true);
    for (name, elements) in [
        ("text", "(((id)::text))"),
        ("lower", "(lower(id))"),
        ("last", "(id DESC NULLS LAST)"),
        ("Price", "(price)"),
        ("price", "(\"Price\")"),
        ("price", "(id) WHERE (id <> 'price'::text)"),
        ("color", "(id) WHERE (id <> 'red'::b.color)"),
        ("b", "(id) WHERE (id <> 'red'::b.color)"),
    ] {
        let mut comparison = comparison(
            vec![table(
                "t",
                &[id(), column(name, "text", false)],
                &[index("i", elements)],
            )],
            vec![table("t", &[id()], &[])],
        );
        comparison.left_out.insert(0);
        assert_eq!(comparison.statements(true).len(), 1, "{name} in {elements}");
    }
}

#[test]
fn a_generated_column_and_its_index_are_left_out_with_what_it_reads() {
    let id = || column("id", "integer", true);
    let doubled = ColumnDefinition {
        default: ColumnDefault::Generated {
            expression: "(price * 2)".to_owned(),
            stored: true,
        },
        ..column("doubled", "integer", false)
    };
    let mut comparison = comparison(
        vec![table(
            "t",
            &[id(), column("price", "integer", false), doubled],
            &[index("on_doubled", "(doubled)")],
        )],
        vec![table("t", &[id()], &[])],
    );
    comparison.left_out.insert(0);
    assert!(comparison.statements(true).is_empty());
    assert_eq!(comparison.held_by(1).collect::<Vec<_>>(), [0]);
    assert_eq!(comparison.held_by(2).collect::<Vec<_>>(), [0]);
    comparison.left_out.clear();
    assert_eq!(comparison.statements(true).len(), 3);
}

/// `t (id, code, price)` with `indexes`, of which the target lacks `price`, and a new table
/// `u (r)` whose key `references` `t`. The target's `t` has the constraint `there`.
fn keys_kept(indexes: &[IndexDefinition], there: Option<&str>, references: &str) -> bool {
    let id = || column("id", "integer", true);
    let code = || column("code", "integer", false);
    let mut new = table("u", &[column("r", "integer", false)], &[]);
    new.1.constraints.push(ConstraintDefinition {
        name: "fk".to_owned(),
        definition: format!("FOREIGN KEY (r) REFERENCES b.{references}"),
        references: Some(("b".to_owned(), "t".to_owned())),
    });
    let mut old = table("t", &[id(), code()], &[]);
    old.1
        .constraints
        .extend(there.map(|definition| ConstraintDefinition {
            name: "key".to_owned(),
            definition: definition.to_owned(),
            references: None,
        }));
    let price = column("price", "integer", false);
    let origin = table("t", &[id(), code(), price], indexes);
    let mut comparison = comparison(vec![origin, new], vec![old]);
    comparison.left_out.insert(0);
    comparison.statements(false).concat().contains("REFERENCES")
}

#[test]
fn a_new_table_loses_only_the_keys_that_cannot_be_created() {
    let unique = |name: &str, elements: &str| IndexDefinition {
        unique: true,
        ..index(name, elements)
    };
    let covering = || [unique("i", "(code) INCLUDE (price)")];
    assert!(!keys_kept(&[], None, "t(price)"));
    assert!(!keys_kept(&covering(), None, "t(code)"));
    assert!(!keys_kept(
        &[unique("i", "(code, price)")],
        None,
        "t(price, code)"
    ));
    // The target has a key there already, or the script creates another.
    assert!(keys_kept(&covering(), Some("UNIQUE (code)"), "t(code)"));
    let two = [covering()[0].clone(), unique("j", "(code DESC)")];
    assert!(keys_kept(&two, None, "t(code)"));
    // Not held back by the column.
    assert!(keys_kept(&covering(), None, "t(id)"));
}
