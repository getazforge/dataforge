use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use df_core::export::NewFile;
use df_driver_api::{Canceller, DriverError};
use tokio::sync::Notify;

use super::stoppable;

/// Records whether the export's new file was still there when the cancel started.
#[derive(Debug)]
struct Recorder {
    folder: std::path::PathBuf,
    during_export: AtomicBool,
}

#[async_trait]
impl Canceller for Recorder {
    async fn cancel(&self) -> Result<(), DriverError> {
        let files = fs::read_dir(&self.folder).is_ok_and(|files| files.count() == 2);
        self.during_export.store(files, Ordering::Relaxed);
        Ok(())
    }
}

#[tokio::test]
async fn a_stopped_export_cancels_the_statement_and_leaves_the_target_alone() {
    let folder = std::env::temp_dir().join(format!("df-cli-stopped-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let target = folder.join("out.csv");
    fs::write(&target, "old").unwrap();
    let canceller = Arc::new(Recorder {
        folder: folder.clone(),
        during_export: AtomicBool::new(false),
    });
    let midway = Notify::new();
    let export = async {
        let new = NewFile::create(&target).map_err(anyhow::Error::from)?;
        fs::write(new.path(), "half").map_err(anyhow::Error::from)?;
        midway.notify_one();
        std::future::pending::<()>().await;
        new.keep().await.map_err(anyhow::Error::from)?;
        Ok(())
    };
    let stop = async {
        midway.notified().await;
        Ok(())
    };

    let stopped = stoppable(export, stop, canceller.clone()).await;

    let error = stopped.err().unwrap().text(false);
    assert_eq!(error, "error: interrupted: nothing was exported");
    assert!(canceller.during_export.load(Ordering::Relaxed));
    assert_eq!(fs::read_to_string(&target).unwrap(), "old");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    fs::remove_dir_all(&folder).unwrap();
}
