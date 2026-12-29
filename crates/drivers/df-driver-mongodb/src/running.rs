//! The operation a session is running, as the canceller sees it, and how it is stopped.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use df_driver_api::DriverError;
use mongodb::Client;
use mongodb::bson::{Bson, doc, oid::ObjectId};
use tokio::sync::watch;

use crate::error;

/// How long to wait before looking again for an operation that has not ended.
const RETRY: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Running,
    /// Asked to stop; it ends when the server says so.
    Stopping,
    /// Could not be stopped, so its reply is not waited for any longer.
    Abandoned,
    Ended,
}

#[derive(Debug)]
pub(crate) struct Running {
    /// The `comment` of its commands, by which the server's list of operations shows it.
    tag: String,
    stage: watch::Sender<Stage>,
}

impl Running {
    pub(crate) fn tag(&self) -> &str {
        &self.tag
    }

    pub(crate) fn is_stopping(&self) -> bool {
        *self.stage.borrow() == Stage::Stopping
    }

    pub(crate) async fn abandoned(&self) {
        self.reaches(Stage::Abandoned).await;
    }

    async fn reaches(&self, stage: Stage) {
        // The sender is `self`'s, so waiting on it cannot fail.
        let _ = self.stage.subscribe().wait_for(|now| *now == stage).await;
    }

    /// Moves on, unless it has already ended.
    fn advance(&self, stage: Stage) {
        self.stage.send_if_modified(|now| {
            let runs = *now != Stage::Ended;
            if runs {
                *now = stage;
            }
            runs
        });
    }

    /// Stops the operation and waits until it has ended. It may not have reached the server
    /// yet, or be between two batches, so it is looked for until then.
    pub(crate) async fn stop(&self, client: &Client, limit: Duration) -> Result<(), DriverError> {
        self.advance(Stage::Stopping);
        let stop = async {
            while *self.stage.borrow() != Stage::Ended {
                self.kill(client).await?;
                let _ = tokio::time::timeout(RETRY, self.reaches(Stage::Ended)).await;
            }
            Ok(())
        };
        let stopped = tokio::time::timeout(limit, stop)
            .await
            .unwrap_or_else(|_| Err(error::timed_out()));
        if stopped.is_err() {
            self.advance(Stage::Abandoned);
        }
        stopped
    }

    /// Ends what the server is running of it now. Users see and may end their own operations
    /// without any privilege.
    pub(crate) async fn kill(&self, client: &Client) -> Result<(), DriverError> {
        let admin = client.database("admin");
        let tagged = doc! {"$or": [
            {"command.comment": &self.tag},
            {"cursor.originatingCommand.comment": &self.tag},
        ]};
        let search = doc! {
            "aggregate": 1,
            "pipeline": [{"$currentOp": {}}, {"$match": tagged}, {"$project": {"opid": 1}}],
            "cursor": {},
        };
        let run = async |command| {
            let reply = admin.run_command(command).await;
            reply.map_err(|err| error::from_mongo(&err))
        };
        let found = run(search).await?;
        let found = found
            .get_document("cursor")
            .and_then(|cursor| cursor.get_array("firstBatch"))
            .map_err(|_| error::unexpected("$currentOp"))?;
        for operation in found.iter().filter_map(Bson::as_document) {
            if let Some(id) = operation.get("opid") {
                run(doc! {"killOp": 1, "op": id.clone()}).await?;
            }
        }
        Ok(())
    }
}

/// Where a session keeps what it is running: one operation at a time, or none.
#[derive(Debug, Default)]
pub(crate) struct Slot(Mutex<Option<Arc<Running>>>);

impl Slot {
    pub(crate) fn current(&self) -> Option<Arc<Running>> {
        self.lock().clone()
    }

    /// Starts an operation, which ends when what is returned is dropped.
    pub(crate) fn start(&self) -> Occupied<'_> {
        let running = Arc::new(Running {
            tag: format!("dataforge-{}", ObjectId::new().to_hex()),
            stage: watch::Sender::new(Stage::Running),
        });
        *self.lock() = Some(running.clone());
        Occupied {
            slot: self,
            running,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Running>>> {
        // Only cloned or replaced whole, so a poisoned lock holds a consistent value.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Occupied<'s> {
    slot: &'s Slot,
    pub(crate) running: Arc<Running>,
}

impl Drop for Occupied<'_> {
    fn drop(&mut self) {
        self.running.stage.send_replace(Stage::Ended);
        self.slot.lock().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_that_comes_late_changes_nothing() {
        let slot = Slot::default();
        assert!(slot.current().is_none());
        let occupied = slot.start();
        let first = slot.current().unwrap();
        first.advance(Stage::Stopping);
        assert!(occupied.running.is_stopping());
        drop(occupied);
        assert!(slot.current().is_none());
        first.advance(Stage::Stopping);
        assert_eq!(*first.stage.borrow(), Stage::Ended);

        let next = slot.start();
        assert!(!next.running.is_stopping());
        assert_ne!(next.running.tag(), first.tag());
    }
}
