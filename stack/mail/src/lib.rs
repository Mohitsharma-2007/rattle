//! `mail`: sending e-mail, in plain Rust. A message builder (RFC 5322,
//! with MIME per RFC 2045-2047 and RFC 2231) and a blocking SMTP client
//! (RFC 5321).
//!
//! Owns: `message` (building the bytes of a message: headers, text and
//! HTML parts, attachments), `encoding` (base64, quoted-printable,
//! encoded-words) and `smtp` (the client conversation over plain TCP).
//! Never absorbs: reading the clock (the `Date` header is given by the
//! caller), TLS (there is none: see the security note below), or any
//! other crate.
//!
//! **There is no TLS.** The SMTP client speaks plain TCP, so a password
//! sent with `AUTH PLAIN` crosses the network in clear text (base64 does
//! not encrypt). `AUTH PLAIN` is therefore only allowed when the peer
//! address is loopback, or when the caller sets
//! `Options::allow_cleartext_auth` explicitly. Do not use this crate to
//! send credentials across an untrusted network.
//!
//! The properties kept, tested in `tests.rs`:
//! - A header value with CR, LF or NUL is refused, never folded into a
//!   new header (header injection); an attachment's filename and content
//!   type are checked the same way;
//! - An SMTP address with CR, LF, spaces or angle brackets is refused
//!   (command injection);
//! - Non-ASCII header values are written as encoded-words (RFC 2047,
//!   each at most 67 characters); in an address, a non-ASCII addr-spec
//!   is refused (RFC 2047 section 5 forbids an encoded-word there), and
//!   a non-ASCII attachment filename is percent-encoded (RFC 2231);
//! - Long message headers are folded, and no line of a built message
//!   exceeds 998 bytes (RFC 5322);
//! - Text is quoted-printable, attachments are base64 wrapped at 76
//!   characters (RFC 2045);
//! - `AUTH PLAIN` is refused to a non-loopback peer unless explicitly
//!   allowed;
//! - A server error is returned with its code.

pub mod encoding;
pub mod message;
pub mod smtp;

pub use message::{Attachment, Error as MessageError, Message, MAX_LINE};
pub use smtp::{Client, Error as SmtpError, Options};

#[cfg(test)]
mod tests;
