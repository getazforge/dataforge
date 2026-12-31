//! Ordering and filtering a table from its grid, which every engine with SQL is checked
//! with; the module of each runs it on a table.

use df_core::TableGrid;
use df_core::grid::clauses::{Comparison, Direction, Order, and_condition};
use df_driver_api::Engine;

/// The table to run [`check`] on: `name` is `Full Name` as the engine quotes it.
pub fn script(table: &str, name: &str) -> [String; 2] {
    [
        format!(
            "create table {table} (id int primary key, {name} varchar(20), \
             price decimal(10,2), sold date)"
        ),
        format!(
            "insert into {table} values (1, 'O''Brien \"x\"', 9.50, '2025-01-02'), \
             (2, null, 12.25, '2025-03-04'), (3, 'Ann', 9.50, null)"
        ),
    ]
}

/// The first column of the rows shown.
fn ids(grid: &TableGrid) -> String {
    let rows = grid.window().rows.iter();
    rows.map(|row| row[0].clone().unwrap()).collect()
}

/// Filters and orders the grid, which shows the rows of [`script`], as its cells and
/// headers do.
pub async fn check(engine: Engine, mut grid: TableGrid) {
    use Comparison::{Equal, Greater, IsNotNull, IsNull, Less, NotEqual};
    let shown = grid.window().clone();
    assert_eq!(ids(&grid), "123");
    for (row, column, comparison, expected) in [
        (0, 0, Equal, "1"),
        (0, 0, NotEqual, "23"),
        (0, 1, Equal, "1"),
        (0, 1, NotEqual, "3"),
        (1, 1, IsNull, "2"),
        (1, 1, IsNotNull, "13"),
        (0, 2, Equal, "13"),
        (0, 2, Greater, "2"),
        (1, 2, Less, "13"),
        (0, 3, Equal, "1"),
        (0, 3, Greater, "2"),
        (1, 3, Less, "1"),
        (2, 3, IsNull, "3"),
    ] {
        let value = shown.rows[row][column].clone().unwrap_or_default();
        let typed = "id < 3 or id = 3";
        let column = &shown.columns[column];
        for filter in ["", typed] {
            let filter = and_condition(engine, filter, column, comparison, &value).unwrap();
            let applied = grid.apply(&filter, "").await;
            applied.unwrap_or_else(|error| panic!("{engine} {filter}: {error}"));
            assert_eq!(ids(&grid), expected, "{engine} {filter}");
        }
    }

    let order = |text: &str| Order::read(engine, text).unwrap();
    let price = order("").only("price", Some(Direction::Ascending));
    let both = order(&price)
        .with("id", Some(Direction::Descending))
        .unwrap();
    let named = order("").only("Full Name", Some(Direction::Descending));
    let named = order(&named)
        .with("id", Some(Direction::Ascending))
        .unwrap();
    for (text, column, place, first) in [(both, "id", 2, "312"), (named, "Full Name", 1, "13")] {
        grid.apply("price < 20", &text).await.unwrap();
        // The engines put NULL at one end or the other.
        let ids = ids(&grid);
        let ids = if place == 1 {
            ids.replace('2', "")
        } else {
            ids
        };
        assert_eq!(ids, first, "{engine} {text}");
        let direction = Some((place, Direction::Descending));
        assert_eq!(order(&text).of(column), direction);
    }
}
