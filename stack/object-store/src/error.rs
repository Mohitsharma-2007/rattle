//! The errors of the object store client.
//!
//! Owns: `Error`, which says what went wrong without ever printing a secret.
//! Errors from the server carry the HTTP status and the XML `Code` element
//! (such as `NoSuchKey` or `AccessDenied`), which is how S3-compatible
//! services report why an object operation failed.

use std::fmt;

/// What the server said when it refused an operation: the HTTP status and
/// the XML `Code` element of the error body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerError {
    /// The HTTP status code (e.g. 404, 403).
    pub status: u16,
    /// The XML `Code` element (e.g. `NoSuchKey`, `AccessDenied`). Empty when
    /// the body had no such element.
    pub code: String,
    /// The XML `Message` element, when present.
    pub message: String,
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.code.is_empty() {
            write!(f, "server returned status {}", self.status)
        } else {
            write!(f, "server returned {} ({})", self.status, self.code)
        }
    }
}

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The object key or bucket name is empty, holds a control character or
    /// a `.` or `..` segment. Refused before anything is sent.
    BadKey(&'static str),
    /// The endpoint is not a host with an optional port. Refused before
    /// anything is sent.
    BadEndpoint(&'static str),
    /// A header name or value is not valid (a control byte, or a name that
    /// is not a token).
    BadHeader(&'static str),
    /// The date given by the caller is not valid.
    BadDate(&'static str),
    /// The request is over a size limit: the body, the key, or the headers.
    TooLarge(&'static str),
    /// The server refused the operation. Carries the status and the XML
    /// `Code` element.
    Server(ServerError),
    /// The HTTP client could not send the request (no connection, timeout,
    /// malformed answer). The text says which.
    Client(&'static str),
    /// The connection could not be secured, or was cut: the certificate of
    /// the server was refused, say. The text says why.
    Tls(tls::stream::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadKey(w) => write!(f, "bad object key: {w}"),
            Error::BadEndpoint(w) => write!(f, "bad endpoint: it {w}"),
            Error::BadHeader(w) => write!(f, "bad header: {w}"),
            Error::BadDate(w) => write!(f, "bad date: {w}"),
            Error::TooLarge(w) => write!(f, "too large: {w}"),
            Error::Server(e) => e.fmt(f),
            Error::Client(w) => write!(f, "client error: {w}"),
            Error::Tls(e) => write!(f, "no secure connection to the object store: {e}"),
        }
    }
}

impl std::error::Error for Error {}
