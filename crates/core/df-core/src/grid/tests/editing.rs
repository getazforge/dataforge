//! What waits in the tab: staging, changing and reverting edits.

use df_driver_api::Param;

use super::*;
use crate::CoreError;
use crate::grid::Change;

#[tokio::test]
async fn edits_of_a_row_merge_and_each_change_reverts_alone() {
    let mut grid = keyed(1).await;
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    grid.edit_cell(0, "mood", None).unwrap();
    grid.edit_cell(0, "label", Some("y".into())).unwrap();
    grid.edit_cell(1, "label", Some("z".into())).unwrap();
    grid.delete_row(1).unwrap();
    let preview = grid.preview();
    assert_eq!(
        preview.iter().map(|d| d.sql.as_str()).collect::<Vec<_>>(),
        [
            "update s.t set label = $1, mood = $2 where id = $3",
            "delete from s.t where id = $1"
        ]
    );
    assert_eq!(
        preview[0].params,
        [
            Some(Param::Text("y".into())),
            None,
            Some(Param::Text("1".into()))
        ]
    );

    assert!(matches!(grid.revert(1), Some(Change::Delete { .. })));
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.revert(5), None);
    assert!(grid.take_sent().is_empty());
}

/// [`keyed`] with a new row, an edit of two cells of the first row and the deletion of
/// the second one pending, in that order, after a submit that failed at the first.
async fn refused_changes() -> TableGrid {
    let mut grid = keyed(0).await;
    grid.insert_row(vec![("label".into(), Some("n".into()))])
        .unwrap();
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    grid.edit_cell(0, "mood", None).unwrap();
    grid.delete_row(1).unwrap();
    grid.submit().await.unwrap_err();
    assert_eq!(grid.failed_change(), Some(0));
    grid
}

fn statements(grid: &TableGrid) -> Vec<String> {
    grid.preview().into_iter().map(|dml| dml.sql).collect()
}

#[tokio::test]
async fn a_new_row_changes_in_its_place() {
    let mut grid = refused_changes().await;
    let others = grid.pending()[1..].to_vec();

    grid.set_insert_value(0, "mood", Some("ok".into())).unwrap();
    grid.set_insert_value(0, "label", None).unwrap();

    let values = vec![
        ("label".into(), None.into()),
        ("mood".into(), Some("ok".to_owned()).into()),
    ];
    assert_eq!(grid.pending()[0], Change::Insert { values });
    assert_eq!(grid.pending()[1..], others);
    assert_eq!(grid.failed_change(), None);
}

#[tokio::test]
async fn a_new_row_refuses_a_value_and_other_changes_are_not_new_rows() {
    let mut grid = refused_changes().await;
    let pending = grid.pending().to_vec();

    let refused = grid.set_insert_value(0, "mood", Some("glad".into()));
    assert!(matches!(refused, Err(CoreError::NotAnEnumLabel { .. })));
    let refused = grid.set_insert_value(0, "nope", None);
    assert!(matches!(refused, Err(CoreError::UnknownColumn(_))));
    for index in [1, 2, 9] {
        grid.set_insert_value(index, "label", None).unwrap();
    }

    assert_eq!(grid.pending(), pending);
    assert_eq!(grid.failed_change(), Some(0));
}

#[tokio::test]
async fn an_emptied_cell_of_a_new_document_is_a_field_it_does_not_have() {
    let mut grid = keyed(1).await;
    grid.engine = Engine::MongoDb;
    grid.columns[1].type_name = "string".into();
    grid.insert_row(vec![("label".into(), Some("n".into()))])
        .unwrap();
    grid.set_insert_value(0, "label", None).unwrap();
    assert_eq!(grid.pending(), [Change::Insert { values: Vec::new() }]);
}

#[tokio::test]
async fn a_reverted_cell_leaves_the_other_changes_in_their_place() {
    let mut grid = refused_changes().await;
    let insert = "insert into s.t (label) values ($1)";
    let delete = "delete from s.t where id = $1";
    let pending = grid.pending().to_vec();
    // Neither an unedited cell nor a deleted row has an edit to drop.
    grid.revert_cell(0, "id");
    grid.revert_cell(1, "label");
    assert_eq!(grid.pending(), pending);
    assert_eq!(grid.failed_change(), Some(0));

    grid.revert_cell(0, "label");
    let update = "update s.t set mood = $1 where id = $2";
    assert_eq!(statements(&grid), [insert, update, delete]);
    assert_eq!(grid.failed_change(), None);

    grid.revert_cell(0, "mood");
    assert_eq!(statements(&grid), [insert, delete]);
}

#[tokio::test]
async fn a_reverted_change_clears_the_failed_mark() {
    let mut grid = refused_changes().await;
    grid.revert(9);
    assert_eq!(grid.failed_change(), Some(0));
    grid.revert(1);
    assert_eq!(grid.failed_change(), None);
}

#[tokio::test]
async fn a_value_outside_the_enum_is_refused_before_anything_is_sent() {
    let mut grid = keyed(1).await;
    assert_eq!(
        grid.allowed_values("mood"),
        Some(&["sad".into(), "ok".into()][..])
    );
    assert_eq!(grid.allowed_values("label"), None);
    let refused = grid.edit_cell(0, "mood", Some("glad".into())).unwrap_err();
    assert!(matches!(refused, CoreError::NotAnEnumLabel { .. }));
    assert!(grid.pending().is_empty());
    grid.submit().await.unwrap();
    assert!(grid.take_sent().is_empty());
}

#[tokio::test]
async fn a_keyless_table_edits_by_its_row_locator_or_not_at_all() {
    let details = TableDetails {
        columns: vec![column("label", &[])],
        row_locator: Some("ctid".into()),
        ..TableDetails::default()
    };
    let session = Scripted {
        details: details.clone(),
        rows: rows(&["ctid", "label"], &[&["(0,1)", "dup"], &["(0,2)", "dup"]]),
        rows_affected: 1,
        xact_state: "1",
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), Engine::Postgres, "s", "t", 10)
        .await
        .unwrap();
    assert_eq!(
        grid.take_sent().last().unwrap(),
        "select ctid, * from s.t limit 11"
    );
    assert_eq!(grid.window().columns.len(), 1);
    grid.edit_cell(1, "label", Some("one".into())).unwrap();
    let preview = grid.preview();
    assert_eq!(
        preview[0].sql,
        "update s.t set label = $1 where ctid = $2 and label is not distinct from $3"
    );
    let param = |value: &str| Some(Param::Text(value.into()));
    assert_eq!(preview[0].params[1..], [param("(0,2)"), param("dup")]);

    let session = Scripted {
        details: TableDetails {
            row_locator: None,
            ..details
        },
        rows: rows(&["label"], &[&["dup"]]),
        rows_affected: 1,
        xact_state: "1",
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), Engine::Postgres, "s", "t", 10)
        .await
        .unwrap();
    let refused = grid.edit_cell(0, "label", None).unwrap_err();
    assert!(matches!(refused, CoreError::NotEditable(_)));
}
