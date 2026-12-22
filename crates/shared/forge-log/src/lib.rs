//! The application log: `tracing` events written to a file, without secrets.
//!
//! A caller marks a sensitive field by its name, so that code emitting events depends
//! only on `tracing`:
//!
//! - `secret.*`: passwords, tokens, keys.
//! - `bound.*`: values bound to a statement's parameters.
//!
//! Such fields are written as `<redacted>`. Only the names are inspected: a secret put
//! in an ordinary field or in the message is written as given.

mod directory;
mod redact;

use std::io;
use std::path::Path;

use tracing::{Level, Subscriber};
use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::util::{SubscriberInitExt, TryInitError};

#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error("cannot create the log directory: {0}")]
    Directory(#[from] io::Error),
    #[error("cannot open the log file: {0}")]
    File(#[from] InitError),
    #[error("logging is already set up: {0}")]
    AlreadySet(#[from] TryInitError),
}

/// Writes the process's events at `info` and above to `file_name` in `directory`, which
/// only the current user can read. Each event is written as it happens. Callable once.
pub fn init(directory: &Path, file_name: &str) -> Result<(), LogError> {
    directory::create_private(directory)?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::NEVER)
        .filename_prefix(file_name)
        .build(directory)?;
    subscriber(file).try_init()?;
    Ok(())
}

fn subscriber<W>(writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_ansi(false)
        .fmt_fields(redact::fields())
        .with_writer(writer)
        .finish()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn written(emit: fn()) -> String {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        tracing::subscriber::with_default(subscriber(move || writer.clone()), emit);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn only_marked_fields_are_redacted() {
        type Case = (&'static str, fn(), &'static str, bool);
        let cases: [Case; 4] = [
            (
                "secret field",
                || tracing::info!(secret.password = "hunter2", "event"),
                "secret.password=<redacted>",
                false,
            ),
            (
                "bound values",
                || tracing::info!(bound.values = ?["hunter2"], "event"),
                "bound.values=<redacted>",
                false,
            ),
            (
                "ordinary field",
                || tracing::info!(host = "hunter2", "event"),
                "host=\"hunter2\"",
                true,
            ),
            (
                "span field",
                || {
                    let span = tracing::info_span!("connect", secret.token = "hunter2");
                    span.in_scope(|| tracing::info!("event"));
                },
                "secret.token=<redacted>",
                false,
            ),
        ];
        for (name, emit, expected, value_written) in cases {
            let log = written(emit);
            assert!(log.contains("event"), "{name}: {log}");
            assert!(log.contains(expected), "{name}: {log}");
            assert_eq!(log.contains("hunter2"), value_written, "{name}: {log}");
        }
    }

    #[test]
    fn events_below_info_are_not_written() {
        type Case = (&'static str, fn(), bool);
        let cases: [Case; 4] = [
            ("trace", || tracing::trace!("event"), false),
            ("debug", || tracing::debug!("event"), false),
            ("info", || tracing::info!("event"), true),
            ("error", || tracing::error!("event"), true),
        ];
        for (name, emit, expected) in cases {
            assert_eq!(written(emit).contains("event"), expected, "{name}");
        }
    }
}
