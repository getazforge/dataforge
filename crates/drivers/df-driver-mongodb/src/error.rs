use df_driver_api::{DriverError, ErrorKind};
use mongodb::bson::RawDocument;
use mongodb::error::{Error, ErrorKind as MongoKind};

/// The server's `Interrupted`, `CursorKilled` and `CursorNotFound`: how a killed operation ends.
const STOPPED: [&str; 3] = ["11601", "237", "43"];

pub(crate) fn from_mongo(err: &Error) -> DriverError {
    // The crate's own text carries labels and the raw reply, so each kind is worded here.
    let connection = |message: String| DriverError::new(ErrorKind::Connection, message);
    match &*err.kind {
        MongoKind::Command(err) => server(err.code, &err.message),
        MongoKind::Authentication { message, .. } => {
            DriverError::new(ErrorKind::Server, format!("the login failed: {message}"))
        }
        MongoKind::Io(err) => connection(err.to_string()),
        MongoKind::DnsResolve { message, .. }
        | MongoKind::InvalidTlsConfig { message, .. }
        | MongoKind::IncompatibleServer { message, .. } => connection(message.clone()),
        MongoKind::ServerSelection { .. } => connection("the server does not answer".to_owned()),
        MongoKind::ConnectionPoolCleared { .. } => connection("the connection was lost".to_owned()),
        MongoKind::Shutdown => closed(),
        MongoKind::Bson(err) => from_bson(err),
        other => DriverError::new(ErrorKind::Server, other.to_string()),
    }
}

/// A reply that is not the BSON it should be.
pub(crate) fn from_bson(err: &mongodb::bson::error::Error) -> DriverError {
    DriverError::new(ErrorKind::Server, err.to_string())
}

fn server(code: i32, message: &str) -> DriverError {
    DriverError {
        code: Some(code.to_string()),
        ..DriverError::new(ErrorKind::Server, message)
    }
}

/// The failure of a write whose command succeeded: the server reports it inside the reply.
pub(crate) fn check_write(reply: &RawDocument) -> Result<(), DriverError> {
    let failed = reply
        .get_array("writeErrors")
        .and_then(|errors| errors.get_document(0))
        .or_else(|_| reply.get_document("writeConcernError"));
    match failed {
        Ok(err) => {
            let message = err.get_str("errmsg").unwrap_or("the write failed");
            // Of several documents, those before the one that failed stay written.
            let message = match reply.get_i32("n") {
                Ok(written @ 1..) => format!("{message} ({written} written before the failure)"),
                _ => message.to_owned(),
            };
            Err(server(err.get_i32("code").unwrap_or_default(), &message))
        }
        // The reply has neither.
        Err(_) => Ok(()),
    }
}

/// Whether `err` is what an operation that was killed answers.
pub(crate) fn is_stopped(err: &DriverError) -> bool {
    err.code
        .as_deref()
        .is_some_and(|code| STOPPED.contains(&code))
}

pub(crate) fn unexpected(command: &str) -> DriverError {
    DriverError::new(
        ErrorKind::Server,
        format!("the server's reply to {command} was not understood"),
    )
}

pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorKind::Cancelled, "the statement was cancelled")
}

pub(crate) fn abandoned() -> DriverError {
    DriverError::new(
        ErrorKind::Cancelled,
        "the statement was cancelled, but the server may still be running it",
    )
}

pub(crate) fn closed() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the session is closed")
}

pub(crate) fn timed_out() -> DriverError {
    DriverError::new(ErrorKind::Connection, "the connection timed out")
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{RawDocumentBuf, rawdoc};

    use super::*;

    #[test]
    fn a_write_that_failed_is_an_error_though_its_command_succeeded() {
        let failed =
            |reply: RawDocumentBuf| check_write(&reply).map_err(|err| (err.code, err.message));
        assert_eq!(failed(rawdoc! {"ok": 1.0, "n": 1}), Ok(()));
        let duplicate = rawdoc! {
            "ok": 1.0, "n": 0, "writeErrors": [{"index": 0, "code": 11000, "errmsg": "E11000 dup"}],
        };
        let expected = (Some("11000".to_owned()), "E11000 dup".to_owned());
        assert_eq!(failed(duplicate), Err(expected));
        let partly = rawdoc! {
            "ok": 1.0, "n": 2, "writeErrors": [{"index": 2, "code": 11000, "errmsg": "E11000 dup"}],
        };
        let expected = "E11000 dup (2 written before the failure)".to_owned();
        assert_eq!(failed(partly), Err((Some("11000".to_owned()), expected)));
        let concern = rawdoc! {
            "ok": 1.0, "n": 0, "writeConcernError": {"code": 64, "errmsg": "waiting timed out"},
        };
        let expected = (Some("64".to_owned()), "waiting timed out".to_owned());
        assert_eq!(failed(concern), Err(expected));
    }
}
