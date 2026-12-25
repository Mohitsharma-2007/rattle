//! `mail`: sending e-mail, in plain Rust. A message builder (RFC 5322,
//! with MIME per RFC 2045-2047 and RFC 2231) and a blocking SMTP client
//! (RFC 5321).
//!
//! Owns: `address` (reading `Name <user@host>` and lists of them),
//! `message` (building the bytes of a message: headers, text and HTML
//! parts, attachments), `encoding` (base64, quoted-printable,
//! encoded-words), `smtp` (the client conversation) and `secure` (the
//! connection under it, bare or inside TLS). Never absorbs: reading the
//! clock for a message (the `Date` header is given by the caller), the
//! TLS protocol (`tls`) or the check of a certificate (`x509`).
//!
//! **TLS is on only when you ask for it**, with `Options::tls`: from the
//! first byte (port 465) or by `STARTTLS` (port 587). The certificate is
//! always checked, and a server that does not do TLS is an error, never a
//! way back to plain text. Without it everything crosses the network in
//! clear text, a password too (base64 does not encrypt). `AUTH PLAIN` is
//! therefore only sent inside TLS, to loopback, or when the caller sets
//! `Options::allow_cleartext_auth` explicitly.
//!
//! The properties kept, tested in `tests.rs`, `tests/address.rs` and
//! `tests/secure.rs`:
//! - A text that is not an address is refused where one has to be, by the
//!   message builder and by the SMTP client, which then sends no command.
//!   The error has the place and the reason, except for the characters of
//!   the two checks below, which are refused before the text is read;
//! - A header value with CR, LF or NUL is refused, never folded into a
//!   new header (header injection); an attachment's filename and content
//!   type are checked the same way;
//! - An SMTP address with CR, LF, NUL, spaces or angle brackets is
//!   refused (command injection);
//! - Non-ASCII header values are written as encoded-words (RFC 2047,
//!   each at most 67 characters); of an address only the name may be
//!   non-ASCII (RFC 2047 section 5 forbids an encoded-word in the rest),
//!   and a non-ASCII attachment filename is percent-encoded (RFC 2231);
//! - Long message headers are folded, and no line of a built message
//!   exceeds 998 bytes (RFC 5322);
//! - Text is quoted-printable, attachments are base64 wrapped at 76
//!   characters (RFC 2045);
//! - `AUTH PLAIN` is refused to a non-loopback peer without TLS unless
//!   explicitly allowed;
//! - With TLS, the certificate is checked before a password or a message
//!   goes out; bytes that come between the answer to `STARTTLS` and the
//!   handshake are refused, and what the server said before it is not
//!   used after it;
//! - A server error is returned with its code.

pub mod address;
pub mod encoding;
pub mod message;
pub mod secure;
pub mod smtp;

pub use address::{Error as AddressError, ErrorKind as AddressErrorKind, Mailbox};
pub use message::{Attachment, Error as MessageError, Message, MAX_LINE};
pub use secure::{Tls, TlsMode};
pub use smtp::{Client, Error as SmtpError, Options};
pub use x509::trust::Roots;

#[cfg(test)]
mod tests;
