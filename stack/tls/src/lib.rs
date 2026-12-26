//! TLS 1.3 (RFC 9846) as pure code, in two halves. The formats: records, handshake messages, the
//! `ClientHello` that a server reads and the messages that it writes, and alerts: bytes in, values
//! out, and values in, bytes out. And the keys: the key schedule and the protection of records
//! for `TLS_CHACHA20_POLY1305_SHA256` and `TLS_AES_128_GCM_SHA256`. No input or output.
//!
//! Plain Rust, tested and not proved. A grammar in AnTT with a theorem that
//! what is read is the one reading is the goal (as for `http`, see
//! `rattle/examples/http`); none exists yet. It reads what strangers send
//! before anything has been checked, so the rules are: no panic and no read
//! past the end for any input, no allocation that grows with a length field
//! (only with the bytes that are there), every refusal an [`Error`] that names
//! the alert to send (RFC 9846 section 6.2), every length checked against what
//! is there, and bytes left over refused where the RFC says so. It has had no
//! outside review. Do not put it in front of the internet on the strength of
//! these tests.
//!
//! | Module | What |
//! |---|---|
//! | `error` | alerts and the `Error` type |
//! | `reader` | the cursor and the writer that all formats use |
//! | `plaintext` | the record header and unprotected records |
//! | `handshake` | the handshake header and the joining of messages over records |
//! | `extension` | extension lists and the bodies of the extensions that a server uses |
//! | `client_hello` | reading a `ClientHello`, and writing it back |
//! | `server` | writing and reading `ServerHello`, `HelloRetryRequest`, `EncryptedExtensions`, `CertificateRequest`, `Certificate`, `CertificateVerify`, `Finished` |
//! | `schedule` | the key schedule, traffic keys, `finished_key`, key update and the transcript hash |
//! | `suite` | the two cipher suites, which is preferred, and how much one key may protect |
//! | `record` | `Sealer` and `Opener`: protecting and opening records |
//! | `connection` | `ServerConnection`: the server side of a handshake and of the data after it, as bytes in and bytes out |
//! | `client_auth` | `ClientAuth`: whether a server asks its clients for a certificate, and the `ClientCertVerifier` that the caller must pass in for it; no certificate checking of its own |
//! | `client` | `ClientConnection`: the client side of a handshake and of the data after it, with a `CertVerifier` that the caller must pass in; no certificate checking of its own |
//! | `negotiate` | what a server answers to a `ClientHello`: the choice, a retry or a refusal with its alert |
//! | `stream` | `TlsStream`: `ClientConnection` over a socket as `Read + Write`: the handshake, `close_notify` on close, an end of the socket without one an error, a deadline for the socket |
//! | `pem` | certificates and a P-256 private key from PEM text, and the public key that a certificate holds |
//! | `quic` | `QuicHandshake`: the handshake of `connection` and `client` for QUIC (RFC 9001), without records: bytes by encryption level and traffic secrets out |
//! | `ticket` | session tickets: `NewSessionTicket`, and `Tickets`, the keys that a server seals its tickets with, how they are made, changed and dropped |
//! | `recordlayer` | the record layer of one connection: sorting records by type before opening, joining messages, cutting output into records |
//!
//! The tests are in a `mod tests` at the bottom of each source file, and in
//! `traces.rs` (the traces of RFC 8448, hellos of real clients, and the
//! mutation tests that go through every module). `openssl_sessions.rs` opens recorded sessions of
//! OpenSSL with `record` and checks their Finished messages with `schedule`.

pub mod client;
pub mod client_auth;
pub mod client_hello;
pub mod connection;
pub mod error;
pub mod extension;
pub mod handshake;
pub mod negotiate;
pub mod pem;
pub mod plaintext;
pub mod quic;
pub mod reader;
pub mod record;
pub mod recordlayer;
pub mod schedule;
pub mod server;
pub mod stream;
pub mod suite;
pub mod ticket;

pub use error::{Alert, AlertDescription, AlertLevel, Error, Result};
pub use suite::Suite;

#[cfg(test)]
mod builder;
// The live tests start `openssl`, and Rattle's std has no `process::Child`. Rustc's test build unwinds on a
// panic and Rattle's aborts, so `panic = "unwind"` keeps this module in the first only.
#[cfg(all(test, panic = "unwind"))]
mod connection_openssl;
// (as `connection_openssl`: it starts `openssl`, which Rattle's std cannot)
#[cfg(all(test, panic = "unwind"))]
mod client_openssl;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod client_auth_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod connection_tests;
#[cfg(test)]
mod negotiate_hellos;
#[cfg(test)]
mod openssl_sessions;
#[cfg(test)]
mod pem_fixtures;
#[cfg(test)]
mod quic_tests;
#[cfg(test)]
mod real_hellos;
#[cfg(test)]
mod resumption_tests;
#[cfg(test)]
mod rfc8448;
#[cfg(test)]
mod rfc8448_vectors;
#[cfg(test)]
mod suite_traces;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod traces;
