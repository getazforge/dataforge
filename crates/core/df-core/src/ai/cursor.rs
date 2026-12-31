//! Results that are read a page at a time. The rows of a running statement borrow its
//! session, so a task owns both and gives a page each time it is asked for one. It closes
//! the session, which rolls its transaction back, at the last row, at an error, when
//! nobody asks for [`UNUSED`], and when its [`Cursor`] is dropped.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use df_driver_api::Session;
use tokio::sync::{mpsc, oneshot};

use super::read::{Bounds, Read, ReadAnswer};
use super::{AiError, Assistant};

/// How many results may be open: each holds a connection and a transaction.
const MAX_OPEN: usize = 4;
/// How long one stays open without use.
pub(super) const UNUSED: Duration = Duration::from_secs(120);

type Reply = oneshot::Sender<Result<ReadAnswer, AiError>>;

/// A result with rows still to read.
#[derive(Debug)]
pub(super) struct Cursor {
    id: String,
    source: String,
    /// Of each page.
    bounds: Bounds,
    pages: mpsc::Sender<Reply>,
}

impl Cursor {
    /// `read` on `session`, which starts when its first page is asked for and closes
    /// after `unused` without another.
    pub(super) fn start(
        source: &str,
        session: Box<dyn Session>,
        bounds: Bounds,
        read: Read,
        unused: Duration,
    ) -> Self {
        let (pages, wanted) = mpsc::channel(1);
        tokio::spawn(serve(session, read, unused, wanted));
        Self {
            // Random, so that one from an earlier run of the server is not taken for it.
            id: format!("{:016x}", RandomState::new().hash_one(source)),
            source: source.to_owned(),
            bounds,
            pages,
        }
    }

    async fn page(&self) -> Result<ReadAnswer, AiError> {
        let page = async {
            let gone = || AiError::CursorGone(self.id.clone());
            let (reply, page) = oneshot::channel();
            self.pages.send(reply).await.map_err(|_| gone())?;
            page.await.map_err(|_| gone())?
        };
        self.bounds.in_time(page).await
    }
}

async fn serve(
    mut session: Box<dyn Session>,
    read: Read,
    unused: Duration,
    mut wanted: mpsc::Receiver<Reply>,
) {
    let closer = session.closer();
    // `None` only says that no page is wanted any more.
    let _: Option<()> = give_pages(session.as_mut(), &read, unused, &mut wanted).await;
    closer.close().await;
}

async fn give_pages(
    session: &mut dyn Session,
    read: &Read,
    unused: Duration,
    wanted: &mut mpsc::Receiver<Reply>,
) -> Option<()> {
    let mut reply = wanted.recv().await?;
    let mut rows = match while_awaited(&mut reply, read.start(session)).await? {
        Ok(rows) => rows,
        Err(error) => return reply.send(Err(error)).ok(),
    };
    loop {
        let page = while_awaited(&mut reply, rows.page(read.max)).await?;
        let more = page.as_ref().is_ok_and(|page| page.more_rows);
        reply.send(page).ok()?;
        if !more {
            return None;
        }
        reply = tokio::time::timeout(unused, wanted.recv()).await.ok()??;
    }
}

/// `work`, unless the call that waits for `reply` goes away first.
async fn while_awaited<T>(reply: &mut Reply, work: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        done = work => Some(done),
        () = reply.closed() => None,
    }
}

/// The open cursors, the one used last at the end.
#[derive(Debug, Default)]
pub(super) struct Cursors(Mutex<VecDeque<Cursor>>);

impl Cursors {
    fn open(&self) -> MutexGuard<'_, VecDeque<Cursor>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, cursor: Cursor) {
        let mut open = self.open();
        open.retain(|cursor| !cursor.pages.is_closed());
        while open.len() >= MAX_OPEN {
            open.pop_front();
        }
        open.push_back(cursor);
    }

    fn take(&self, id: &str) -> Option<Cursor> {
        let mut open = self.open();
        let at = open.iter().position(|cursor| cursor.id == id)?;
        open.remove(at)
    }
}

impl Assistant {
    /// The rows that follow the last ones given of the query that `cursor` is of.
    pub async fn next_page(&self, cursor: &str) -> Result<ReadAnswer, AiError> {
        let gone = || AiError::CursorGone(cursor.to_owned());
        let cursor = self.cursors.take(cursor).ok_or_else(gone)?;
        // The user may have turned the access off since.
        self.shared(&cursor.source)?;
        self.page_of(cursor).await
    }

    /// The next page of `cursor`, which stays open if there are more.
    pub(super) async fn page_of(&self, cursor: Cursor) -> Result<ReadAnswer, AiError> {
        let mut page = cursor.page().await?;
        if page.more_rows {
            page.cursor = Some(cursor.id.clone());
            self.cursors.keep(cursor);
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests;
