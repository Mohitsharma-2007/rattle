//! `object-store`: a client for S3-compatible object storage.
//!
//! Owns: AWS Signature Version 4 (header signing and presigned URLs) in
//! `sigv4`, built on `crypto`; percent-encoding of keys and query parameters
//! in `encode` as SigV4 requires; and GET, PUT, HEAD, DELETE of an object
//! over `client` in `Store`, with path-style addressing.
//!
//! `Store::new` takes the roots to trust and speaks https only.
//! `Store::plain_http` is the one way to plain http: use it for a server on
//! this machine or a private network, never across the internet.
//!
//! The properties it keeps, tested in `tests.rs`: nothing is sent to a server
//! whose certificate does not chain to those roots; the signatures match two
//! examples of the Amazon S3 documentation; an empty key, a control
//! character or a `.` or `..` segment is refused before anything is sent;
//! keys are percent-encoded; errors are read from the status and the XML `Code`
//! element; bodies and keys have size limits; secrets never appear in
//! `Debug` output or in any error. The date is given by the caller, never
//! read from the clock.
//!
//! Like `ui`, these files are Rattle's Rust dialect (`.rs`), so rustc builds
//! them today; contracts come when a file is renamed to `.rt`.

pub mod encode;
pub mod error;
pub mod sigv4;
pub mod store;

pub use store::{Config, Store, MAX_BODY, MAX_ERROR_BODY, MAX_KEY};
pub use error::{Error, ServerError};
pub use sigv4::{Credentials, Date, Header, Signed};

#[cfg(test)]
mod tests;
