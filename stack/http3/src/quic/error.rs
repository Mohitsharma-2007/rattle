//! The errors of RFC 9000 that close a connection, and those that only drop a
//! packet.

/// Transport error codes (RFC 9000 section 20.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorCode(pub u64);

impl ErrorCode {
    pub const NO_ERROR: ErrorCode = ErrorCode(0x0);
    pub const INTERNAL_ERROR: ErrorCode = ErrorCode(0x1);
    pub const CONNECTION_REFUSED: ErrorCode = ErrorCode(0x2);
    pub const FLOW_CONTROL_ERROR: ErrorCode = ErrorCode(0x3);
    pub const STREAM_LIMIT_ERROR: ErrorCode = ErrorCode(0x4);
    pub const STREAM_STATE_ERROR: ErrorCode = ErrorCode(0x5);
    pub const FINAL_SIZE_ERROR: ErrorCode = ErrorCode(0x6);
    pub const FRAME_ENCODING_ERROR: ErrorCode = ErrorCode(0x7);
    pub const TRANSPORT_PARAMETER_ERROR: ErrorCode = ErrorCode(0x8);
    pub const CONNECTION_ID_LIMIT_ERROR: ErrorCode = ErrorCode(0x9);
    pub const PROTOCOL_VIOLATION: ErrorCode = ErrorCode(0xa);
    pub const INVALID_TOKEN: ErrorCode = ErrorCode(0xb);
    pub const APPLICATION_ERROR: ErrorCode = ErrorCode(0xc);
    pub const CRYPTO_BUFFER_EXCEEDED: ErrorCode = ErrorCode(0xd);
    pub const KEY_UPDATE_ERROR: ErrorCode = ErrorCode(0xe);
    pub const AEAD_LIMIT_REACHED: ErrorCode = ErrorCode(0xf);
    pub const NO_VIABLE_PATH: ErrorCode = ErrorCode(0x10);

    /// The code that carries a TLS alert (`CRYPTO_ERROR`).
    pub fn from_alert(alert: u8) -> ErrorCode {
        ErrorCode(0x100 + alert as u64)
    }
}

/// Send CONNECTION_CLOSE (type 0x1c) with these two fields and close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportError {
    pub code: ErrorCode,
    /// The type of the frame that caused it, or 0 if none did.
    pub frame_type: u64,
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "QUIC transport error {:#x} in frame type {:#x}", self.code.0, self.frame_type)
    }
}

impl std::error::Error for TransportError {}

/// Why a packet is dropped with no answer. The connection goes on, since
/// anyone on the network can send such a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discard {
    /// The datagram ends inside the header, or before the packet's length.
    Cut,
    /// The bit that is 1 in each packet of version 1 is 0.
    FixedBit,
    /// A connection ID of version 1 is over 20 bytes.
    ConnectionId,
    /// A Version Negotiation packet with no whole list of versions.
    Versions,
    /// A Retry packet with no token.
    NoToken,
    /// Too short to hold the sample of header protection.
    NoSample,
    /// There is no key for it: it comes too early, or its key was thrown away.
    NoKeys,
    /// The tag is wrong: another key, or the packet was changed.
    Forged,
}

impl std::fmt::Display for Discard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Discard::Cut => "the packet is cut short",
            Discard::FixedBit => "the fixed bit is 0",
            Discard::ConnectionId => "a connection ID is over 20 bytes",
            Discard::Versions => "the list of versions is empty or cut",
            Discard::NoToken => "the Retry packet has no token",
            Discard::NoSample => "the packet is too short to sample",
            Discard::NoKeys => "there is no key for the packet",
            Discard::Forged => "the tag does not match",
        })
    }
}

impl std::error::Error for Discard {}
