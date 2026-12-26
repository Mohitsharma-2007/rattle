//! `http3`: HTTP/3 for the Rattle back end. See issue #273.
//!
//! Owns (currently): the packets of QUIC version 1, when to acknowledge them, the
//! recovery of lost ones, the streams with their limits, a connection's IDs, addresses
//! and end, the connection that joins them with the handshake of `tls`, and which
//! connection a datagram is for (`quic`, RFC 9000, RFC 9001 and RFC 9002), and what
//! HTTP/3 puts on those streams: frames and stream types (`frame`), `settings`, header
//! fields compressed with QPACK (`qpack`, RFC 9204), the rules on requests and responses
//! (`message`, RFC 9114), and the server's side of it all on the streams of a connection
//! (`server`). The UDP socket is in `stack/https`.
//!
//! All of it is pure: no sockets, no clocks, no threads and no `unsafe`. Like
//! the rest of `stack/`, these files use Rattle's Rust dialect (`.rs`), so
//! `rustc` builds them today; contracts come when moved to `.rt`.

pub mod error;
pub mod frame;
pub mod message;
pub mod qpack;
pub mod quic;
pub mod server;
pub mod settings;

#[cfg(test)]
mod rfc9001_vectors;
#[cfg(test)]
mod tests;
