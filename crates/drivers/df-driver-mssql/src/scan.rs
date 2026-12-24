//! Rows read on demand. A `tiberius` result borrows the client, which is needed back to
//! cancel, so one future owns both and hands the rows over a channel. It only runs while
//! the stream is being read.

use async_trait::async_trait;
use df_driver_api::{Column, DriverError, ErrorKind, Row, RowStream};
use futures_util::future::BoxFuture;
use tokio::sync::mpsc;

use crate::decode::Results;
use crate::link::{Client, Link};
use crate::placeholders::Statement;
use crate::{cancel, error, execute};

/// Rows the socket may be read ahead of the consumer.
const ROWS_IN_FLIGHT: usize = 64;

enum Message {
    Columns(Vec<Column>),
    Row(Row),
    Failed(DriverError),
}

pub(crate) struct MssqlRowStream<'a> {
    link: &'a Link,
    columns: Vec<Column>,
    rows: mpsc::Receiver<Message>,
    /// `None` once the result has been read.
    producer: Option<BoxFuture<'a, ()>>,
}

/// Starts `statement`, which must return rows. Whether it does is only known once it has
/// run, so one that returns none has still taken effect.
pub(crate) async fn start<'a>(
    client: &'a mut Client,
    link: &'a Link,
    sent: &'a mut Vec<String>,
    statement: Statement,
) -> Result<MssqlRowStream<'a>, DriverError> {
    let (sender, rows) = mpsc::channel(ROWS_IN_FLIGHT);
    let mut stream = MssqlRowStream {
        link,
        columns: Vec::new(),
        rows,
        producer: Some(Box::pin(produce(client, link, sent, statement, sender))),
    };
    match stream.receive().await {
        Some(Message::Columns(columns)) => stream.columns = columns,
        Some(Message::Failed(e)) => return Err(e),
        // The producer's first message is one of those two.
        Some(Message::Row(_)) | None => return Err(error::closed()),
    }
    Ok(stream)
}

async fn produce(
    client: &mut Client,
    link: &Link,
    sent: &mut Vec<String>,
    statement: Statement,
    sender: mpsc::Sender<Message>,
) {
    let read = read(client, link, statement, &sender);
    let failure = match link.unless_cancelled(read).await {
        Some(outcome) => link.settle(outcome).err(),
        None => {
            cancel::stop(client, link, sent).await;
            Some(error::cancelled())
        }
    };
    if let Some(failure) = failure {
        // A send fails only when the stream is gone, and nothing wants the error then.
        let _ = sender.send(Message::Failed(failure)).await;
    }
}

async fn read(
    client: &mut Client,
    link: &Link,
    statement: Statement,
    sender: &mpsc::Sender<Message>,
) -> Result<(), DriverError> {
    let mut results = Results::open(execute::start(client, statement).await?, link).await?;
    if results.columns.is_empty() {
        return Err(DriverError::new(
            ErrorKind::Unsupported,
            "the statement does not return rows",
        ));
    }
    if sender
        .send(Message::Columns(results.columns.clone()))
        .await
        .is_err()
    {
        return Ok(());
    }
    while let Some(row) = results.next_row().await? {
        if sender.send(Message::Row(row)).await.is_err() {
            break;
        }
    }
    Ok(())
}

impl MssqlRowStream<'_> {
    /// The next message, running the producer for as long as there is none.
    async fn receive(&mut self) -> Option<Message> {
        loop {
            tokio::select! {
                biased;
                message = self.rows.recv() => return message,
                () = async {
                    if let Some(producer) = &mut self.producer {
                        producer.await;
                    }
                }, if self.producer.is_some() => self.producer = None,
            }
        }
    }
}

#[async_trait]
impl RowStream for MssqlRowStream<'_> {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    async fn next_batch(&mut self, max: usize) -> Result<Vec<Row>, DriverError> {
        if self.link.is_closed() {
            return Err(error::closed());
        }
        let mut batch = Vec::with_capacity(max.min(4096));
        while batch.len() < max {
            match self.receive().await {
                Some(Message::Row(row)) => batch.push(row),
                Some(Message::Failed(e)) => return Err(e),
                Some(Message::Columns(_)) | None => break,
            }
        }
        Ok(batch)
    }
}
