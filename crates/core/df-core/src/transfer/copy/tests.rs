use df_driver_api::Column as ResultColumn;

use super::*;
use crate::test_session::Scripted;

fn id(table: &str) -> TableId {
    TableId {
        schema: "s".to_owned(),
        table: table.to_owned(),
    }
}

fn plan(target: &str, mode: CopyMode) -> CopyPlan {
    CopyPlan {
        source: id("t"),
        target: id(target),
        same_database: true,
        columns: vec![ColumnMap {
            from: "id".to_owned(),
            to: "id".to_owned(),
        }],
        mode,
    }
}

fn source(rows: usize) -> Scripted {
    Scripted {
        details: Some(TableDetails {
            columns: vec![ColumnInfo {
                name: "id".to_owned(),
                type_name: "integer".to_owned(),
                nullable: false,
                enum_labels: Vec::new(),
            }],
            ..TableDetails::default()
        }),
        result: Some((
            vec![ResultColumn {
                name: "id".to_owned(),
                type_name: "text".to_owned(),
            }],
            (0..rows).map(|n| vec![Some(n.to_string())]).collect(),
        )),
        ..Scripted::default()
    }
}

async fn copy(plan: &CopyPlan, cancel: bool) -> (Result<u64, CoreError>, Vec<String>) {
    let (mut from, mut to) = (source(2), Scripted::default());
    let copied = copy_table(
        (&mut from, Engine::Postgres),
        (&mut to, Engine::Postgres),
        plan,
        &AtomicBool::new(cancel),
        &mut |_| {},
    )
    .await;
    (copied, to.sent)
}

#[tokio::test]
async fn refuses_to_replace_without_the_targets_name_and_to_copy_onto_itself() {
    let replace = |confirmed: &str| CopyMode::Replace {
        confirmed: confirmed.to_owned(),
    };
    let (copied, sent) = copy(&plan("u", replace("s.t")), false).await;
    assert!(matches!(copied, Err(CoreError::ReplaceNotConfirmed(name)) if name == "s.u"));
    assert!(sent.is_empty());

    let (copied, sent) = copy(&plan("T", CopyMode::Append), false).await;
    assert!(matches!(copied, Err(CoreError::CopyOntoItself(_))));
    assert!(sent.is_empty());
}

#[tokio::test]
async fn replaces_inside_the_transaction_and_rolls_back_a_cancelled_copy() {
    let confirmed = CopyMode::Replace {
        confirmed: "s.u".to_owned(),
    };
    let (copied, sent) = copy(&plan("u", confirmed), true).await;

    assert!(matches!(copied, Err(CoreError::CopyCancelled)));
    assert_eq!(
        sent,
        [
            "set time zone 'UTC'",
            "begin",
            "delete from s.u",
            "rollback"
        ]
    );
}

#[test]
fn drops_the_utc_offset_and_no_other() {
    assert_eq!(without_utc("2025-01-02 03:04:05+00"), "2025-01-02 03:04:05");
    assert_eq!(
        without_utc("2025-01-02 03:04:05.0000000 +00:00"),
        "2025-01-02 03:04:05.0000000"
    );
    assert_eq!(
        without_utc("2025-01-02 03:04:05+02"),
        "2025-01-02 03:04:05+02"
    );
}
