//! Reading one long value in parts, on a session of its own. Whoever drops the answer has
//! no more use for it, so what runs is then cancelled on the server.

use std::future::Future;

use df_core::grid::RowId;
use df_core::value_panel::Part;
use df_core::{CoreError, ValuePanel};
use df_driver_api::DriverError;

use super::command::Reply;
use super::{Backend, BrowseCommand, Core, Opener, worker::answer};

/// A cell of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueAt {
    pub schema: String,
    pub table: String,
    pub row: RowId,
    pub column: String,
}

impl Backend {
    /// Reads the first part of the value `at`, letting go of the one read before; without
    /// it, the next part of that one.
    pub fn read_value(
        &self,
        at: Option<ValueAt>,
    ) -> impl Future<Output = Result<Part, String>> + use<> {
        self.browse(move |reply| BrowseCommand::ReadValue(at, reply))
    }
}

impl Core {
    /// Opens the value `at`, or goes on with the open one.
    pub(super) async fn read_value(&self, at: Option<ValueAt>, mut reply: Reply<Part>) {
        let mut slot = self.value.lock().await;
        // Another cell was chosen while the one before was being read.
        if reply.is_closed() {
            return;
        }
        // Not put back after a failure: the next value may find another session that answers.
        let open = slot.take();
        let read = match at {
            Some(at) => self.open_value(open, at, &mut reply).await,
            None => go_on(open, &mut reply).await,
        };
        let part = read.map(|(panel, part)| {
            *slot = Some(panel);
            part
        });
        answer(reply, part);
    }

    async fn open_value(
        &self,
        open: Option<ValuePanel>,
        at: ValueAt,
        reply: &mut Reply<Part>,
    ) -> Result<(ValuePanel, Part), CoreError> {
        let session = match open {
            Some(panel) => panel.into_session(),
            // The grid has the value too, which is no reason to ask for a password.
            None => self.session_without_asking(Opener::Value).await?,
        };
        let canceller = session.canceller();
        let engine = self.config().engine;
        let opening = ValuePanel::open(session, engine, &at.schema, &at.table, at.row, &at.column);
        let panel = while_wanted(reply, canceller.cancel(), opening).await?;
        let part = panel.first_part();
        Ok((panel, part))
    }
}

async fn go_on(
    open: Option<ValuePanel>,
    reply: &mut Reply<Part>,
) -> Result<(ValuePanel, Part), CoreError> {
    let no_value = || CoreError::UnexpectedResult("no value is open".into());
    let mut panel = open.ok_or_else(no_value)?;
    let canceller = panel.canceller();
    let part = while_wanted(reply, canceller.cancel(), panel.next_part()).await?;
    Ok((panel, part))
}

/// Waits for `work`, cancelling it on the server once nobody waits for `reply`.
async fn while_wanted<T>(
    reply: &mut Reply<Part>,
    cancel: impl Future<Output = Result<(), DriverError>>,
    work: impl Future<Output = T>,
) -> T {
    tokio::pin!(work);
    tokio::select! {
        done = &mut work => return done,
        () = reply.closed() => {}
    }
    if let Err(err) = cancel.await {
        eprintln!("df-app: cancel failed: {err}");
    }
    work.await
}

#[cfg(test)]
mod tests {
    use tokio::sync::{Notify, oneshot};

    use super::*;

    #[tokio::test]
    async fn a_read_nobody_waits_for_is_cancelled() {
        // The statement ends when the server is told to cancel it.
        let cancelled = Notify::new();
        let cancel = async {
            cancelled.notify_one();
            Ok(())
        };
        let (mut reply, answer) = oneshot::channel();
        drop(answer);
        while_wanted(&mut reply, cancel, cancelled.notified()).await;
    }

    #[tokio::test]
    async fn a_read_that_is_waited_for_ends_by_itself() {
        let cancel = async { panic!("nobody left") };
        let (mut reply, _answer) = oneshot::channel();
        assert_eq!(while_wanted(&mut reply, cancel, async { 1 }).await, 1);
    }
}
