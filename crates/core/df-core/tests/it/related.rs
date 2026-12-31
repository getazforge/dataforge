//! Following foreign keys from both ends, which every engine with them is checked with;
//! the module of each runs it on two tables.

use df_core::TableGrid;
use df_core::grid::related::{Relation, referencing};
use df_driver_api::{Engine, Session};

/// The tables to run [`check`] on, by their names in a statement: a key of two columns, and
/// one of `bytes`, of which `value` and `other` are two. The first row of `parent` has two
/// of `child`, whose last one has no parent.
pub fn script(parent: &str, child: &str, (bytes, value, other): (&str, &str, &str)) -> [String; 4] {
    [
        format!(
            "create table {parent} (region varchar(10) not null, code int not null, \
             doc_id {bytes} not null unique, primary key (region, code))"
        ),
        format!(
            "create table {child} (id int primary key, r varchar(10), c int, doc {bytes}, \
             foreign key (r, c) references {parent} (region, code), \
             foreign key (doc) references {parent} (doc_id))"
        ),
        format!("insert into {parent} values ('it''s', 3, {value}), ('it''s', 4, {other})"),
        format!(
            "insert into {child} values (1, 'it''s', 3, {value}), (2, 'it''s', 3, null), \
             (3, null, 3, null)"
        ),
    ]
}

/// The first column of the rows shown.
fn firsts(grid: &TableGrid) -> Vec<&str> {
    let rows = grid.window().rows.iter();
    rows.map(|row| row[0].as_deref().unwrap()).collect()
}

/// Goes from the child to its parent and back.
pub async fn check(
    engine: Engine,
    schema: &str,
    (parent, child): (&str, &str),
    mut session: impl AsyncFnMut() -> Box<dyn Session>,
) {
    let children = TableGrid::open(session().await, engine, schema, child, 10)
        .await
        .unwrap();
    for column in ["r", "c", "doc"] {
        let to = children.open_related(session().await, 0, column).await;
        let to = to.unwrap_or_else(|error| panic!("{engine} {column}: {error}"));
        assert_eq!(to.window().rows.len(), 1, "{engine} {}", to.filter());
        assert_eq!(to.window().rows[0][1].as_deref(), Some("3"));
        children
            .open_related(session().await, 2, column)
            .await
            .expect_err("a NULL points to nothing");
    }

    let parents = TableGrid::open(session().await, engine, schema, parent, 10)
        .await
        .unwrap();
    let relations = referencing(session().await.as_mut(), schema, parent)
        .await
        .unwrap();
    assert_eq!(relations.len(), 2, "{engine} {relations:?}");
    let window = parents.window();
    let row = window
        .rows
        .iter()
        .find(|row| row[1].as_deref() == Some("3"));
    let row: Vec<_> = row.unwrap().iter().map(Option::as_deref).collect();
    for (column, found_by, expected) in [
        ("region", vec!["r", "c"], vec!["1", "2"]),
        ("doc_id", vec!["doc"], vec!["1"]),
    ] {
        let on = |relation: &&Relation| relation.is_on(column);
        let relation = relations.iter().find(on).unwrap();
        assert_eq!((&*relation.schema, &*relation.table), (schema, child));
        assert_eq!(relation.found_by().collect::<Vec<_>>(), found_by);
        let filter = relation.filter(engine, &window.columns, &row).unwrap();
        let mut found = TableGrid::open(session().await, engine, schema, child, 10)
            .await
            .unwrap();
        found
            .apply(&filter, "id")
            .await
            .unwrap_or_else(|error| panic!("{engine} {filter}: {error}"));
        assert_eq!(firsts(&found), expected, "{engine} {filter}");
    }
}
