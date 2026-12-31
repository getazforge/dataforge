//! Files of which many rows are refused and the others stored.

use df_core::import::{ImportOptions, ImportReport, OnError, REJECTIONS_KEPT};
use df_core::{CoreError, Format};

use super::{options, places};

/// Has `import` store 600 rows of a file in which 1,200 more, between them and over
/// several batches, repeat a key.
pub(crate) async fn skips_many(import: impl AsyncFnOnce(&str) -> Result<ImportReport, CoreError>) {
    let ids = (1..=300).chain([1; 1_200]).chain(301..=600);
    let lines: String = ids.map(|id| format!("{id}\n")).collect();
    let report = import(&format!("id\n{lines}")).await.unwrap();
    assert_eq!((report.imported, report.total_rejected), (600, 1_200));
    let kept: Vec<_> = report.rejected.iter().map(|r| r.line).collect();
    let first: Vec<_> = (302..302 + REJECTIONS_KEPT as u64).collect();
    assert_eq!(kept, first);
}

#[tokio::test]
async fn refused_rows_are_counted_past_those_kept() {
    for mut place in places("many").await {
        let table = format!("{}.many", place.schema);
        let create = format!("create table {table} (id integer primary key)");
        place.run(&create).await;
        let skip = ImportOptions {
            on_error: OnError::SkipAndReport,
            ..options(Format::Csv)
        };
        skips_many(async |csv| {
            let path = place.write(csv);
            place.import(&path, "many", skip).await
        })
        .await;
        let count = place.rows(&format!("select count(*) from {table}")).await;
        assert_eq!(count, [[Some("600".to_owned())]]);
    }
}
