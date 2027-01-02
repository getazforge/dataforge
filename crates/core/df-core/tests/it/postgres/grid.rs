//! Editing rows through the grid.

use df_core::TableGrid;
use df_core::grid::Staged;
use df_driver_api::Engine;

use super::view_ddl::{run, session};
use crate::guard::DropGuard;

#[tokio::test]
async fn cells_take_their_default_and_an_expression() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_set_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.t (id int primary key, qty int default 7, at timestamptz, fresh bool \
         generated always as (at > timestamptz '2020-01-01 00:00+00') stored)",
        "insert into {s}.t values (1, 1, '2000-01-01 00:00+00')",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let mut grid = TableGrid::open(Box::new(s), Engine::Postgres, &schema, "t", 10)
        .await
        .unwrap();
    let now = || Staged::Expression("now()".into());

    grid.edit_cell(0, "qty", Staged::Default).unwrap();
    grid.edit_cell(0, "at", now()).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("2".to_owned()).into()),
        ("qty".into(), Staged::Default),
        ("at".into(), now()),
    ])
    .unwrap();
    grid.submit().await.unwrap();

    assert!(grid.pending().is_empty());
    let rows = &grid.window().rows;
    assert_eq!(rows.len(), 2);
    for (row, id) in rows.iter().zip(["1", "2"]) {
        let [read_id, qty, _, fresh] = &row[..] else {
            panic!("four columns: {row:?}");
        };
        assert_eq!(read_id.as_deref(), Some(id));
        assert_eq!(qty.as_deref(), Some("7"));
        assert!(
            matches!(fresh.as_deref(), Some("t" | "true")),
            "{row:?} holds the time of the submit"
        );
    }
}
