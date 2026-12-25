use std::time::Duration;

use async_trait::async_trait;
use df_driver_api::{Canceller, DriverError};
use tiberius::Command;
use tiberius::error::Error;

use crate::link::{Client, Link};

/// How long the server has to acknowledge a cancel before the connection is given up.
const ACKNOWLEDGE_TIMEOUT: Duration = Duration::from_secs(5);

const PROBE: &str = "select 'df-resync'";

/// The session notices the request and sends the server a TDS attention on its own
/// connection, so this only has to tell it to.
#[async_trait]
impl Canceller for Link {
    async fn cancel(&self) -> Result<(), DriverError> {
        self.request_cancel();
        Ok(())
    }
}

/// How `tiberius` says it read a whole message and found no acknowledgement in it.
const NO_ACKNOWLEDGEMENT: &str = "Never got a DONE token acknowledging the Attention";

/// Stops the request whose response was abandoned.
///
/// SQL Server ends the interrupted response and acknowledges the attention in a message of
/// its own when the statement had not sent anything yet. `cancel_query` reads the first
/// only and fails, so the client is told to discard one more message. A probe then shows
/// whether requests and responses are in step again; a connection that is not is closed
/// rather than left answering the wrong statement.
pub(crate) async fn stop(client: &mut Client, link: &Link, sent: &mut Vec<String>) {
    match tokio::time::timeout(ACKNOWLEDGE_TIMEOUT, client.cancel_query()).await {
        Ok(Ok(())) => return,
        Ok(Err(Error::Protocol(message))) if message.starts_with(NO_ACKNOWLEDGEMENT) => {
            discard_next_message(client).await;
        }
        Ok(Err(_)) | Err(_) => {}
    }
    sent.push(PROBE.to_owned());
    let answered = tokio::time::timeout(ACKNOWLEDGE_TIMEOUT, answers_probe(client)).await;
    if !matches!(answered, Ok(true)) {
        link.close();
    }
}

/// Makes the next request read away one message before it is sent. `tiberius` 0.13.0
/// marks the connection as having a response to discard before it encodes a request, so
/// one that cannot be encoded, here for its overlong procedure name, sends nothing and
/// leaves that mark. The version is pinned for this; the live cancel tests check it.
async fn discard_next_message(client: &mut Client) {
    let unsendable = "x".repeat(usize::from(u16::MAX) + 1);
    // It always fails, which is the point.
    let _ = Command::new(unsendable).exec(client).await;
}

async fn answers_probe(client: &mut Client) -> bool {
    let Ok(stream) = client.simple_query(PROBE).await else {
        return false;
    };
    let Ok(Some(row)) = stream.into_row().await else {
        return false;
    };
    matches!(row.try_get::<&str, _>(0), Ok(Some("df-resync")))
}
