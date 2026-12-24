//! Close codes and what a close frame may hold (RFC 6455 sections 5.5.1 and
//! 7.4), and the errors that a peer's bad bytes turn into.
//!
//! Owns: `CloseCode`, `Close`, `parse_close` and `Error`.
//! Never absorbs: the closing handshake itself, which is `connection`.
//! The properties it keeps, tested in `tests.rs`: a `CloseCode` is one that
//! may be on the wire (1000 to 1003, 1007 to 1014, 3000 to 4999) and no
//! other, so neither the decoder nor the encoder can have a 1005, a 1006, a
//! 1015 or a number from outside the registry; a close body is empty, or a
//! code and UTF-8 text, and a body of one byte is refused; every `Error`
//! names the close code that the RFC gives for it; `Misuse`, the one error
//! that is the caller's own, names 1011.

/// A status code that may be in a close frame.
///
/// 1005, 1006 and 1015 are for an application that wants to say "no code was
/// there", "the connection dropped" and "TLS failed" to itself; RFC 6455
/// section 7.4.1 forbids sending them. 1004 is reserved, 0 to 999 unused,
/// 1016 to 2999 unassigned and 5000 and up out of range (section 7.4.2).
/// 1012 to 1014 are in the IANA registry of close codes, which RFC 6455 set up
/// (section 11.7), so they are accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseCode(u16);

impl CloseCode {
    /// The purpose of the connection is fulfilled.
    pub const NORMAL: CloseCode = CloseCode(1000);
    /// A server going down, or a browser leaving the page.
    pub const GOING_AWAY: CloseCode = CloseCode(1001);
    /// The peer broke the protocol.
    pub const PROTOCOL_ERROR: CloseCode = CloseCode(1002);
    /// A kind of data this endpoint cannot accept.
    pub const UNSUPPORTED_DATA: CloseCode = CloseCode(1003);
    /// Data that does not fit its type: text that is not UTF-8.
    pub const INVALID_DATA: CloseCode = CloseCode(1007);
    /// A message that breaks a policy; for a rule that has no better code.
    pub const POLICY_VIOLATION: CloseCode = CloseCode(1008);
    /// A message too big to process.
    pub const TOO_BIG: CloseCode = CloseCode(1009);
    /// The client wanted an extension that the server did not return.
    pub const MANDATORY_EXTENSION: CloseCode = CloseCode(1010);
    /// An unexpected condition stopped the endpoint.
    pub const INTERNAL_ERROR: CloseCode = CloseCode(1011);

    /// `code`, if it may be on the wire.
    pub fn new(code: u16) -> Option<CloseCode> {
        match code {
            1000..=1003 | 1007..=1014 | 3000..=4999 => Some(CloseCode(code)),
            _ => None,
        }
    }

    /// The number.
    pub fn get(self) -> u16 {
        self.0
    }
}

/// A close frame that has a code, as received. The decoder only hands out
/// codes that may be on the wire, and a reason that is UTF-8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Close {
    pub code: CloseCode,
    /// Text for people debugging; the RFC leaves its meaning to the
    /// application and says not to show it to end users (section 5.5.1).
    pub reason: String,
}

/// What the peer did wrong (or, for `Misuse`, the caller), and the close
/// code that RFC 6455 gives for it.
/// The text is fixed, so it can go into the close frame that answers the
/// fault without a byte of the peer's own data in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The bytes are not a valid frame sequence: close code 1002 (sections
    /// 5.2, 5.4, 5.5, 7.4.1).
    Protocol(&'static str),
    /// Text, or a close reason, that is not UTF-8: close code 1007 (section
    /// 8.1).
    BadUtf8(&'static str),
    /// A frame or a message over the limits: close code 1009 (section 10.4).
    TooBig(&'static str),
    /// Not the peer's fault but the caller's: the two ways of reading
    /// (`decode::Decoder::feed` and `feed_piece`) were mixed inside one
    /// message. Close code 1011, an error of this endpoint. Unlike the
    /// others it is not kept: nothing was read, and the right call still
    /// works.
    Misuse(&'static str),
}

impl Error {
    /// The code for the close frame that answers this fault.
    pub fn code(&self) -> CloseCode {
        match self {
            Error::Protocol(_) => CloseCode::PROTOCOL_ERROR,
            Error::BadUtf8(_) => CloseCode::INVALID_DATA,
            Error::TooBig(_) => CloseCode::TOO_BIG,
            Error::Misuse(_) => CloseCode::INTERNAL_ERROR,
        }
    }

    /// What went wrong, in under 123 bytes, so it fits a close frame.
    pub fn reason(&self) -> &'static str {
        match self {
            Error::Protocol(r) | Error::BadUtf8(r) | Error::TooBig(r) | Error::Misuse(r) => r,
        }
    }
}

/// Reads the body of a close frame: nothing, or a code and then text.
pub(crate) fn parse_close(body: &[u8]) -> Result<Option<Close>, Error> {
    match body {
        [] => Ok(None),
        [_] => Err(Error::Protocol("a close frame body of one byte")),
        [high, low, reason @ ..] => {
            let code = CloseCode::new(u16::from_be_bytes([*high, *low]))
                .ok_or(Error::Protocol("a close code that may not be on the wire"))?;
            let reason = std::str::from_utf8(reason)
                .map_err(|_| Error::BadUtf8("the close reason is not UTF-8"))?;
            Ok(Some(Close { code, reason: reason.to_string() }))
        }
    }
}
