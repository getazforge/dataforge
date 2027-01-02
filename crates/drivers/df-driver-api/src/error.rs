use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The connection could not be opened or was lost.
    Connection,
    /// The server rejected the statement.
    Server,
    /// The statement was cancelled on request.
    Cancelled,
    /// The driver does not support what was asked.
    Unsupported,
}

/// An error with the server's own diagnostics kept intact, so the UI can show the
/// code, the message and the position in the statement.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub struct DriverError {
    pub kind: ErrorKind,
    pub message: String,
    /// SQLSTATE or the engine's equivalent code.
    pub code: Option<String>,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// 1-based character position in the statement.
    pub position: Option<u32>,
    /// The server's certificate, when the connection failed because it did not pass the
    /// checks and the user may still choose to trust it.
    pub refused_certificate: Option<Box<ServerCertificate>>,
}

/// A certificate as the user is asked about it. What it says of itself is not verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCertificate {
    /// Why it was refused.
    pub reason: String,
    /// The SHA-256 of its DER, as `openssl x509 -fingerprint` prints it.
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    pub not_before: String,
    pub not_after: String,
    /// What [`trusted_certificate`](crate::ConnectionConfig::trusted_certificate) takes.
    pub pem: String,
}

impl DriverError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            code: None,
            detail: None,
            hint: None,
            position: None,
            refused_certificate: None,
        }
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.code {
            Some(code) => write!(f, "[{code}] {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// The byte offset and the text, line break included, of the 1-based `line` of `sql`.
/// Lines end at `\n`, as servers count them, so CRLF is one break.
pub fn line(sql: &str, line: u32) -> Option<(usize, &str)> {
    let index = usize::try_from(line).ok()?.checked_sub(1)?;
    let start = sql.split_inclusive('\n').take(index).map(str::len).sum();
    let text = sql.split_inclusive('\n').nth(index)?;
    Some((start, text))
}

/// The [`DriverError::position`] of byte `at` of `sql`, which may be its end.
pub fn character_position(sql: &str, at: usize) -> Option<u32> {
    u32::try_from(sql.get(..at)?.chars().count() + 1).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_line_and_counts_characters() {
        let sql = "a\r\nñ\nc";
        assert_eq!(line(sql, 2), Some((3, "ñ\n")));
        assert_eq!(line(sql, 3), Some((6, "c")));
        assert_eq!(line(sql, 0), None);
        assert_eq!(line(sql, 4), None);
        assert_eq!(character_position(sql, 6), Some(6));
        assert_eq!(character_position(sql, sql.len()), Some(7));
        assert_eq!(character_position(sql, 4), None);
    }
}
