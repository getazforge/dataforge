use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use df_driver_api::Engine;

use super::*;
use crate::backend::tests::container;

#[tokio::test]
#[ignore = "needs the dfaudit-pg-a container"]
async fn a_stop_ends_the_statement_an_export_waits_for() {
    let core = Core::new(container(Engine::Postgres, 55432));
    let name = format!("df-app-stopped-{}.csv", std::process::id());
    let path = std::env::temp_dir().join(name);
    let cancel = Arc::new(AtomicBool::new(false));
    let export = Export {
        rows: TableRows {
            schema: "pg_catalog".into(),
            table: "pg_class".into(),
            filter: "pg_sleep(30) is not null".into(),
            order: String::new(),
        },
        format: Format::Csv,
        path: path.clone(),
        cancel: cancel.clone(),
    };
    let started = Instant::now();

    let stop = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        cancel.store(true, Ordering::Relaxed);
    };
    let (written, ()) = tokio::join!(core.export_table(export), stop);

    let error = written.expect_err("it was stopped");
    assert!(
        started.elapsed() > Duration::from_secs(1),
        "it ended before: {error}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!path.exists());
}
