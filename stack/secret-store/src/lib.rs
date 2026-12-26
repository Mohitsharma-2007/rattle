//! `secret-store`: reads a secret from a cloud's secret store, by name and
//! version.
//!
//! Owns: `Secret`, the value that was read; `Version` and `Error`, which every
//! cloud shares; and a client for each store: `aws` (AWS Secrets Manager),
//! `google` (Google Cloud Secret Manager), `azure` (Azure Key Vault) and
//! `oracle` (the vaults of Oracle Cloud).
//!
//! The properties it keeps, tested in `tests.rs`: the value never appears in
//! `Debug` output or in an error, and `Secret` has no `Display`, so it can't be
//! put in a log line by mistake; a request goes out over https only, to a server
//! whose certificate the caller's roots vouch for, except to a server on this
//! machine; a name, version or region that isn't one is refused before anything
//! is sent; and an answer about another secret or version is refused.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod aws;
pub mod azure;
mod base64;
mod exchange;
pub mod google;
pub mod oracle;

pub use exchange::{MAX_ANSWER, TIMEOUT};

use std::fmt;

/// The value of a secret. Only `bytes` and `text` give it out.
///
/// It isn't wiped from memory when it is dropped.
#[derive(Clone)]
pub struct Secret {
    value: Vec<u8>,
    version: String,
}

impl Secret {
    /// The value as bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.value
    }

    /// The value as text, or `None` when it isn't UTF-8.
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.value).ok()
    }

    /// The id of the version that was read. It isn't secret.
    pub fn version(&self) -> &str {
        &self.version
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Not even the length: it narrows down a short value.
        f.debug_struct("Secret").field("value", &"[redacted]").field("version", &self.version).finish()
    }
}

/// Which version of a secret to read. Each store says what its ids and labels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version<'a> {
    /// The one in use now.
    Latest,
    /// The one with this id.
    Id(&'a str),
    /// The one that carries this label, such as `AWSPREVIOUS`.
    Label(&'a str),
}

/// Why a secret could not be read. No text of the server is kept, only its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A name, version, region or key that isn't one. Nothing was sent.
    BadRequest(&'static str),
    /// The store refused. `code` is its own word for why, such as
    /// `ResourceNotFoundException`, or empty when it gave none.
    Refused { status: u16, code: String },
    /// The exchange failed: no connection, a certificate that was refused, a timeout.
    Client(client::Error),
    /// An answer that isn't the secret that was asked for.
    BadAnswer(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadRequest(why) => write!(f, "the secret was not asked for: {why}"),
            Error::Refused { status, code } if code.is_empty() => write!(f, "the secret store answered with status {status}"),
            Error::Refused { status, code } => write!(f, "the secret store answered with status {status}: {code}"),
            Error::Client(error) => write!(f, "the secret store was not reached: {error:?}"),
            Error::BadAnswer(why) => write!(f, "the answer of the secret store was refused: {why}"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests;
